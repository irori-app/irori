//! Searchable virtualized restore modal shared by removed-games lists
//! (store removed games in Settings and RomM excluded games in Manage).

use std::collections::HashSet;
use std::future::Future;
use std::ops::Range;
use std::pin::Pin;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
    VirtualListScrollHandle, WindowExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, ScrollStrategy, SharedString, Size,
    Styled as _, Subscription, Window, div, px, rems, size,
};

use super::dialog_helpers::{ModalBodyFn, ModalShellSpec, open_modal_shell};
use super::modal_shell::ModalActionFn;
use super::pill::{CAPSULE_RADIUS, PillTone};
use super::setting_row::capsule_input_shell;
use crate::style::{UiColors, visible_size};
use crate::surface::surface_box;

/// Compact inline row with title, muted summary line, and trailing outline button.
pub fn restore_summary_row(
    title: SharedString,
    summary: SharedString,
    button_id: &'static str,
    button_label: SharedString,
    on_click: ModalActionFn,
    cx: &App,
) -> AnyElement {
    h_flex()
        .w_full()
        .gap_3()
        .items_center()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().text_sm().child(title))
                .child(
                    div()
                        .text_xs()
                        .text_color(UiColors::of(cx).muted)
                        .child(summary),
                ),
        )
        .child(
            Button::new(button_id)
                .debug_selector(move || button_id.to_string())
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .label(button_label)
                .on_click(move |_, window, cx| on_click(window, cx)),
        )
        .into_any_element()
}

/// Non-generic GPUI view wrapping a dynamic summary row that re-renders when its subscription fires.
pub struct RestoreSummaryView {
    render: ModalBodyFn,
    _sub: Subscription,
}

impl Render for RestoreSummaryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        (self.render)(window, cx)
    }
}

/// Construct an [`AnyView`] backed by [`RestoreSummaryView`].
pub fn restore_summary_view(
    subscribe: impl FnOnce(&mut Context<RestoreSummaryView>) -> Subscription,
    render: ModalBodyFn,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| RestoreSummaryView {
        render,
        _sub: subscribe(cx),
    })
    .into()
}

const DEFAULT_MODAL_WIDTH_REMS: f32 = 40.0;
const SINGLE_LINE_ROW_REMS: f32 = 2.5;
const TWO_LINE_ROW_REMS: f32 = 3.25;
const LIST_MAX_REMS: f32 = 24.0;

/// Display strings for one restorable row, built once when the dialog opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreListRow {
    pub id: SharedString,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub badge: SharedString,
    pub muted_title: bool,
    search_key: String,
}

impl RestoreListRow {
    /// Construct a row whose search key matches `title` and `badge` case-insensitively.
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        subtitle: Option<SharedString>,
        badge: impl Into<SharedString>,
        muted_title: bool,
    ) -> Self {
        let title = title.into();
        let badge = badge.into();
        let search_key = format!("{title} {badge}").to_lowercase();
        Self {
            id: id.into(),
            title,
            subtitle,
            badge,
            muted_title,
            search_key,
        }
    }
}

/// Indices of `rows` whose title or badge contains `filter` (all rows when `filter` is blank).
pub fn matching_restore_rows(rows: &[RestoreListRow], filter: &str) -> Vec<usize> {
    let needle = filter.trim().to_lowercase();
    rows.iter()
        .enumerate()
        .filter(|(_, row)| needle.is_empty() || row.search_key.contains(&needle))
        .map(|(index, _)| index)
        .collect()
}

/// Localized labels rendered inside [`RestoreListDialog`].
#[derive(Debug, Clone)]
pub struct RestoreListLabels {
    pub filter_placeholder: SharedString,
    pub no_match: SharedString,
    pub restore: SharedString,
    pub close: SharedString,
    pub restore_all: SharedString,
}

impl RestoreListLabels {
    pub fn new(
        filter_placeholder: SharedString,
        no_match: SharedString,
        restore: SharedString,
        close: SharedString,
        restore_all: SharedString,
    ) -> Self {
        Self {
            filter_placeholder,
            no_match,
            restore,
            close,
            restore_all,
        }
    }
}

/// Formats the success toast after a batch restore finishes.
pub type RestoreSuccessMsgFn = Rc<dyn Fn(&[RestoreListRow], usize) -> SharedString>;

/// Provider returning current localized labels (supports live language switches).
pub type RestoreLabelsFn = Rc<dyn Fn() -> RestoreListLabels>;
/// Formats the remaining row count shown on the left side of the modal footer.
pub type RestoreCountLabelFn = Rc<dyn Fn(usize) -> SharedString>;
/// Optional muted helper line rendered between the search bar and the list.
pub type RestoreHintFn = Rc<dyn Fn(&[RestoreListRow]) -> Option<SharedString>>;
/// Invoked when restoring one or more row ids (already marked busy inside [`RestoreListDialog`]).
pub type RestoreBatchFn =
    Rc<dyn Fn(Vec<SharedString>, Entity<RestoreListDialog>, &mut Window, &mut App)>;
/// Custom handler for the footer's Restore all button.
pub type RestoreAllFn = Rc<dyn Fn(Entity<RestoreListDialog>, &mut Window, &mut App)>;

/// Configuration for [`open_restore_list_dialog`].
pub struct RestoreListDialogSpec {
    pub title: SharedString,
    pub id_prefix: &'static str,
    pub modal_width_rems: f32,
    pub row_height_rems: Option<f32>,
    pub badge_max_w_rems: f32,
    pub labels: RestoreLabelsFn,
    pub count_label: RestoreCountLabelFn,
    pub hint: Option<RestoreHintFn>,
    pub on_restore: RestoreBatchFn,
    pub on_restore_all: Option<RestoreAllFn>,
}

impl RestoreListDialogSpec {
    /// Create a dialog spec where both single-row Restore and Restore all route through `on_restore`.
    pub fn new(
        title: SharedString,
        id_prefix: &'static str,
        labels: RestoreLabelsFn,
        count_label: RestoreCountLabelFn,
        on_restore: RestoreBatchFn,
    ) -> Self {
        Self {
            title,
            id_prefix,
            modal_width_rems: DEFAULT_MODAL_WIDTH_REMS,
            row_height_rems: None,
            badge_max_w_rems: 14.0,
            labels,
            count_label,
            hint: None,
            on_restore,
            on_restore_all: None,
        }
    }

    pub fn badge_max_w(mut self, rems_w: f32) -> Self {
        self.badge_max_w_rems = rems_w;
        self
    }

    pub fn hint(mut self, hint: RestoreHintFn) -> Self {
        self.hint = Some(hint);
        self
    }

    pub fn on_restore_all(mut self, on_restore_all: RestoreAllFn) -> Self {
        self.on_restore_all = Some(on_restore_all);
        self
    }
}

/// Virtualized searchable modal listing items that can be restored individually or all at once.
pub struct RestoreListDialog {
    rows: Vec<RestoreListRow>,
    visible: Rc<Vec<usize>>,
    row_sizes: (usize, Pixels, Rc<Vec<Size<Pixels>>>),
    filter: String,
    restoring: HashSet<SharedString>,
    restoring_all: bool,
    filter_input: Entity<InputState>,
    placeholder: SharedString,
    scroll: VirtualListScrollHandle,
    id_prefix: &'static str,
    row_height_rems: f32,
    badge_max_w_rems: f32,
    labels: RestoreLabelsFn,
    count_label: RestoreCountLabelFn,
    hint: Option<RestoreHintFn>,
    on_restore: RestoreBatchFn,
    on_restore_all: Option<RestoreAllFn>,
    _filter_sub: Subscription,
}

impl RestoreListDialog {
    fn new(
        spec: &RestoreListDialogSpec,
        rows: Vec<RestoreListRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = (spec.labels)().filter_placeholder;
        let initial_placeholder = placeholder.clone();
        let filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(initial_placeholder));
        let filter_sub = cx.subscribe_in(
            &filter_input,
            window,
            |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter = input.read(cx).value().to_string();
                    this.visible = Rc::new(matching_restore_rows(&this.rows, &this.filter));
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            },
        );
        let row_height_rems = spec.row_height_rems.unwrap_or_else(|| {
            if rows.iter().any(|r| r.subtitle.is_some()) {
                TWO_LINE_ROW_REMS
            } else {
                SINGLE_LINE_ROW_REMS
            }
        });
        Self {
            visible: Rc::new((0..rows.len()).collect()),
            rows,
            row_sizes: (0, px(0.), Rc::new(Vec::new())),
            filter: String::new(),
            restoring: HashSet::new(),
            restoring_all: false,
            filter_input,
            placeholder,
            scroll: VirtualListScrollHandle::new(),
            id_prefix: spec.id_prefix,
            row_height_rems,
            badge_max_w_rems: spec.badge_max_w_rems,
            labels: Rc::clone(&spec.labels),
            count_label: Rc::clone(&spec.count_label),
            hint: spec.hint.clone(),
            on_restore: Rc::clone(&spec.on_restore),
            on_restore_all: spec.on_restore_all.clone(),
            _filter_sub: filter_sub,
        }
    }

    /// Current rows remaining in the dialog.
    pub fn rows(&self) -> &[RestoreListRow] {
        &self.rows
    }

    fn begin_restore(&mut self, id: SharedString, cx: &mut Context<Self>) -> bool {
        if self.restoring_all || !self.restoring.insert(id) {
            return false;
        }
        cx.notify();
        true
    }

    fn begin_restore_all(&mut self, cx: &mut Context<Self>) -> Option<Vec<SharedString>> {
        if self.restoring_all || !self.restoring.is_empty() || self.rows.is_empty() {
            return None;
        }
        self.restoring_all = true;
        let ids = self.rows.iter().map(|r| r.id.clone()).collect();
        cx.notify();
        Some(ids)
    }

    /// Complete a restore for `ids`, optionally removing them from the list, closing the dialog
    /// when empty, and returning the removed rows in list order.
    pub fn finish_restore(
        &mut self,
        ids: &[SharedString],
        remove: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<RestoreListRow> {
        self.restoring_all = false;
        for id in ids {
            self.restoring.remove(id);
        }
        let mut removed = Vec::new();
        if remove {
            let mut kept = Vec::with_capacity(self.rows.len());
            for row in self.rows.drain(..) {
                if ids.iter().any(|id| id == &row.id) {
                    removed.push(row);
                } else {
                    kept.push(row);
                }
            }
            self.rows = kept;
            self.visible = Rc::new(matching_restore_rows(&self.rows, &self.filter));
            if self.rows.is_empty() {
                window.close_dialog(cx);
            }
        }
        cx.notify();
        removed
    }

    /// Await an off-thread batch restore task, drop `row_ids` from `dialog`, and show a success
    /// notification when at least one item was restored.
    pub fn complete_restore_task(
        dialog: Entity<Self>,
        row_ids: Vec<SharedString>,
        task: impl Future<Output = Option<usize>> + 'static,
        success_msg: RestoreSuccessMsgFn,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::complete_restore_boxed(dialog, row_ids, Box::pin(task), success_msg, window, cx);
    }

    fn complete_restore_boxed(
        dialog: Entity<Self>,
        row_ids: Vec<SharedString>,
        task: Pin<Box<dyn Future<Output = Option<usize>>>>,
        success_msg: RestoreSuccessMsgFn,
        window: &mut Window,
        cx: &mut App,
    ) {
        let weak = dialog.downgrade();
        window
            .spawn(cx, async move |cx| {
                let restored = task.await.unwrap_or_default();
                weak.update_in(cx, |this, window, cx| {
                    let removed = this.finish_restore(&row_ids, true, window, cx);
                    if restored > 0 {
                        let msg = success_msg(&removed, restored);
                        window.push_notification(Notification::success(msg), cx);
                    }
                })
                .ok();
            })
            .detach();
    }

    fn sizes(&mut self, len: usize, row_h: Pixels) -> Rc<Vec<Size<Pixels>>> {
        if self.row_sizes.0 != len || self.row_sizes.1 != row_h {
            self.row_sizes = (
                len,
                row_h,
                Rc::new((0..len).map(|_| size(px(0.), row_h)).collect()),
            );
        }
        Rc::clone(&self.row_sizes.2)
    }

    fn render_rows(
        &self,
        visible: &[usize],
        range: Range<usize>,
        row_h: Pixels,
        restore_label: &SharedString,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = UiColors::of(cx);
        let entity = cx.entity();
        range
            .filter_map(|position| {
                let index = *visible.get(position)?;
                let row = self.rows.get(index)?;
                let title_col: AnyElement = match &row.subtitle {
                    Some(subtitle) => v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .when(!row.muted_title, |d| d.font_semibold())
                                .when(row.muted_title, |d| d.text_color(c.muted))
                                .child(row.title.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(c.muted)
                                .child(subtitle.clone()),
                        )
                        .into_any_element(),
                    None => div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .when(!row.muted_title, |d| d.font_semibold())
                        .when(row.muted_title, |d| d.text_color(c.muted))
                        .child(row.title.clone())
                        .into_any_element(),
                };
                let badge = Tag::secondary()
                    .small()
                    .rounded_full()
                    .flex_shrink_0()
                    .max_w(rems(self.badge_max_w_rems))
                    .child(div().truncate().child(row.badge.clone()));
                let id = row.id.clone();
                let busy = self.restoring_all || self.restoring.contains(&id);
                let btn_id = format!("{}-restore-{id}", self.id_prefix);
                let btn_selector = btn_id.clone();
                let on_restore = Rc::clone(&self.on_restore);
                let entity = entity.clone();
                let restore = Button::new(SharedString::from(btn_id))
                    .debug_selector(move || btn_selector.clone())
                    .ghost()
                    .small()
                    .rounded_full()
                    .flex_shrink_0()
                    .icon(IconName::RotateCcw)
                    .label(restore_label.clone())
                    .loading(busy)
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        if entity.update(cx, |d, cx| d.begin_restore(id.clone(), cx)) {
                            on_restore(vec![id.clone()], entity.clone(), window, cx);
                        }
                    });
                Some(
                    h_flex()
                        .id(SharedString::from(format!(
                            "{}-row-{index}",
                            self.id_prefix
                        )))
                        .w_full()
                        .h(row_h)
                        .px_3()
                        .gap_3()
                        .items_center()
                        .flex_nowrap()
                        .child(title_col)
                        .child(badge)
                        .child(restore)
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn render_footer(&self, entity: Entity<Self>, cx: &App) -> AnyElement {
        let labels = (self.labels)();
        let count_text = (self.count_label)(self.rows.len());
        let close = Button::new(SharedString::from(format!("{}-close", self.id_prefix)))
            .ghost()
            .rounded_full()
            .label(labels.close)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let all_id = format!("{}-restore-all", self.id_prefix);
        let all_selector = all_id.clone();
        let on_restore = Rc::clone(&self.on_restore);
        let on_restore_all = self.on_restore_all.clone();
        let restore_all = Button::new(SharedString::from(all_id))
            .debug_selector(move || all_selector.clone())
            .outline()
            .rounded_full()
            .icon(IconName::RotateCcw)
            .label(labels.restore_all)
            .loading(self.restoring_all)
            .disabled(self.restoring_all || self.rows.is_empty())
            .on_click(move |_, window, cx| {
                if let Some(custom) = &on_restore_all {
                    custom(entity.clone(), window, cx);
                } else if let Some(ids) = entity.update(cx, |d, cx| d.begin_restore_all(cx)) {
                    on_restore(ids, entity.clone(), window, cx);
                }
            });
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(count_text),
            )
            .child(
                DialogFooter::new()
                    .flex_shrink_0()
                    .child(close)
                    .child(restore_all),
            )
            .into_any_element()
    }
}

impl Render for RestoreListDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let labels = (self.labels)();
        if labels.filter_placeholder != self.placeholder {
            self.placeholder = labels.filter_placeholder.clone();
            let placeholder = self.placeholder.clone();
            self.filter_input
                .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
        }
        let c = UiColors::of(cx);
        let search = capsule_input_shell(cx)
            .w_full()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                Icon::new(IconName::Search)
                    .xsmall()
                    .text_color(c.muted)
                    .flex_shrink_0(),
            )
            .child(
                Input::new(&self.filter_input)
                    .appearance(false)
                    .cleanable(true)
                    .small(),
            );

        let hint = self.hint.as_ref().and_then(|f| f(&self.rows));
        let visible = Rc::clone(&self.visible);
        let rem = window.rem_size();
        let row_h = rem * self.row_height_rems;
        let max_list_h = (visible_size(window).height - rem * 18.0)
            .max(rem * 10.0)
            .min(rem * LIST_MAX_REMS);
        // `p_1p5` on the list box adds 0.375 rem above and below the rows.
        let list_h = (row_h * (visible.len().max(1) as f32) + rem * 0.75).min(max_list_h);
        let list_id = SharedString::from(format!("{}-list", self.id_prefix));
        let restore_label = labels.restore;
        let list: AnyElement = if visible.is_empty() {
            div()
                .w_full()
                .py_8()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(c.muted)
                .child(labels.no_match)
                .into_any_element()
        } else {
            let sizes = self.sizes(visible.len(), row_h);
            v_virtual_list(cx.entity(), list_id, sizes, move |this, range, _, cx| {
                this.render_rows(&visible, range, row_h, &restore_label, cx)
            })
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };

        let dialog_id = format!("{}-dialog", self.id_prefix);
        let dialog_selector = dialog_id.clone();
        v_flex()
            .id(SharedString::from(dialog_id))
            .debug_selector(move || dialog_selector.clone())
            .w_full()
            .gap_3()
            .child(search)
            .children(hint.map(|text| div().text_xs().text_color(c.muted).child(text)))
            .child(
                surface_box(cx)
                    .w_full()
                    .h(list_h)
                    .p_1p5()
                    .overflow_hidden()
                    .child(list),
            )
    }
}

/// Open a searchable virtualized restore modal using [`open_modal_shell`].
pub fn open_restore_list_dialog(
    spec: RestoreListDialogSpec,
    rows: Vec<RestoreListRow>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<RestoreListDialog> {
    let view = cx.new(|cx| RestoreListDialog::new(&spec, rows, window, cx));
    let body_view = view.clone();
    let footer_view = view.clone();
    let mut modal = ModalShellSpec::new(spec.title, spec.modal_width_rems);
    modal.icon = Some((IconName::RotateCcw, PillTone::Primary));
    open_modal_shell(
        modal,
        Rc::new(move |_, _| body_view.clone().into_any_element()),
        Some(Rc::new(move |_, cx| {
            footer_view.read(cx).render_footer(footer_view.clone(), cx)
        })),
        window,
        cx,
    );
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_restore_rows_matches_title_or_badge_ignoring_case() {
        let rows = [
            RestoreListRow::new("steam:1", "Hollow Knight", None, "Steam", false),
            RestoreListRow::new(
                "gog:2",
                "Disco Elysium",
                Some("Dec 23".into()),
                "GOG",
                false,
            ),
        ];
        assert_eq!(matching_restore_rows(&rows, ""), [0, 1]);
        assert_eq!(matching_restore_rows(&rows, "  "), [0, 1]);
        assert_eq!(matching_restore_rows(&rows, "hollow"), [0]);
        assert_eq!(matching_restore_rows(&rows, "GOG"), [1]);
        assert!(matching_restore_rows(&rows, "zelda").is_empty());
    }
}
