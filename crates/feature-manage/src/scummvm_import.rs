//! Pre-import ScummVM checkbox picker dialog (`scummvm.ini` / `ScummVM
//! Preferences`), shared by Onboarding, Getting started, Empty library, and
//! Stores/Importers.

pub(crate) mod state;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
    VirtualListScrollHandle, WindowExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render,
    ScrollStrategy, SharedString, Size, StatefulInteractiveElement as _, Styled as _, Subscription,
    Window, div, rems, size,
};
use irori_extras::scummvm_import::ScummvmPlan;
use irori_ui::components::{ModalShellSpec, PillTone, capsule_input_shell, open_modal_shell};
use irori_ui::focus_zones::{ZoneSlot, register_zone};
use irori_ui::i18n::{LanguageStamp, t, t_args};
use irori_ui::store_ports::emulation::ScummvmUpsertReport;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, visible_size};
use irori_ui::surface::{hover_wash, surface_box};
use irori_ui::theme::UiColors;

use crate::accounts::shorten_home_path;
use crate::common::notify_error;
use state::{ScummvmEntryStatus, ScummvmPickerState, ScummvmSelectionCounts};

const MODAL_WIDTH_REMS: f32 = 44.0;
const ROW_HEIGHT_REMS: f32 = 3.25;
const LIST_MAX_REMS: f32 = 24.0;

/// Result callback when the ScummVM picker closes: `Some(report)` when the user
/// confirmed an import/update, `None` when cancelled or closed without changes.
pub(crate) type OnScummvmDone = Box<dyn FnOnce(Option<ScummvmUpsertReport>, &mut Window, &mut App)>;

/// Format a localized toast string for a completed ScummVM upsert.
pub(crate) fn report_toast_message(report: &ScummvmUpsertReport) -> SharedString {
    match (report.imported, report.updated) {
        (0, 0) => t_args("manage.importers.nothing_new", &[("launcher", "ScummVM")]),
        (1, 0) => t("manage.scummvm_import.toast.imported_one"),
        (n, 0) => t_args(
            "manage.scummvm_import.toast.imported_other",
            &[("count", &n.to_string())],
        ),
        (0, 1) => t("manage.scummvm_import.toast.updated_one"),
        (0, n) => t_args(
            "manage.scummvm_import.toast.updated_other",
            &[("count", &n.to_string())],
        ),
        (imp, upd) => t_args(
            "manage.scummvm_import.toast.both",
            &[
                ("imported", &imp.to_string()),
                ("updated", &upd.to_string()),
            ],
        ),
    }
}

/// Load `scummvm.ini` off the UI thread, open the checkbox picker, show a
/// success/error notification, and invoke `on_finish` when done or cancelled.
pub(crate) fn start_scummvm_import_with_toast(
    on_finish: Box<dyn FnOnce(&mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let done = Rc::new(RefCell::new(Some(on_finish)));
    let err_done = Rc::clone(&done);
    let custom = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .launcher_paths
        .scummvm_path();
    let plan_task = irori_ui::run(cx, async move {
        irori_extras::scummvm_import::plan_async(custom).await
    });
    window
        .spawn(cx, async move |cx| {
            let result = plan_task.await;
            if let Err(e) = cx.update(|window, cx| match result {
                Ok(plan) => open_scummvm_import_dialog(
                    plan,
                    Box::new(move |report, w, cx| {
                        if let Some(rep) = report {
                            crate::common::notify_success(report_toast_message(&rep), w, cx);
                        }
                        if let Some(cb) = done.borrow_mut().take() {
                            cb(cx);
                        }
                    }),
                    window,
                    cx,
                ),
                Err(e) => {
                    notify_error(
                        t_args("manage.importers.failed", &[("launcher", "ScummVM")]),
                        &e,
                        window,
                        cx,
                    );
                    if let Some(cb) = err_done.borrow_mut().take() {
                        cb(cx);
                    }
                }
            }) {
                tracing::debug!("window closed before ScummVM import dialog opened: {e:#}");
            }
        })
        .detach();
}

/// Open the interactive ScummVM picker modal for `plan`.
pub(crate) fn open_scummvm_import_dialog(
    plan: ScummvmPlan,
    on_done: OnScummvmDone,
    window: &mut Window,
    cx: &mut App,
) {
    let existing = crate::emulation_store(cx)
        .map(|store| store.scummvm_targets())
        .unwrap_or_default();
    let shared_done = Rc::new(RefCell::new(Some(on_done)));
    let close_done = Rc::clone(&shared_done);

    let view = cx.new(|cx| ScummvmImportDialog::new(plan, &existing, shared_done, window, cx));
    let body_view = view.clone();
    let footer_view = view.clone();

    let mut spec = ModalShellSpec::new(t("manage.scummvm_import.title"), MODAL_WIDTH_REMS);
    spec.icon = Some((IconName::Import, PillTone::Primary));
    spec.on_close = Some(Rc::new(move |window, cx| {
        if let Some(cb) = close_done.borrow_mut().take() {
            cb(None, window, cx);
        }
    }));

    open_modal_shell(
        spec,
        Rc::new(move |_, _| body_view.clone().into_any_element()),
        Some(Rc::new(move |_, cx| {
            footer_view.read(cx).render_footer(footer_view.clone(), cx)
        })),
        window,
        cx,
    );
}

/// Precomputed display strings for one picker row so `render_rows` avoids
/// per-frame path shortening, display formatting, and tag joins.
struct RowDisplay {
    title: SharedString,
    target: SharedString,
    tags_text: SharedString,
    short_path: SharedString,
    full_path: SharedString,
}

struct ScummvmImportDialog {
    state: ScummvmPickerState,
    rows: Vec<RowDisplay>,
    cached_sizes: (usize, Pixels, Rc<Vec<Size<Pixels>>>),
    filter_input: Entity<InputState>,
    list_focus: FocusHandle,
    scroll: VirtualListScrollHandle,
    importing: bool,
    lang: LanguageStamp,
    on_done: Rc<RefCell<Option<OnScummvmDone>>>,
    _sub: Subscription,
}

impl ScummvmImportDialog {
    fn new(
        plan: ScummvmPlan,
        existing: &std::collections::HashMap<String, std::path::PathBuf>,
        on_done: Rc<RefCell<Option<OnScummvmDone>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.scummvm_import.filter_placeholder"))
        });
        let sub = cx.subscribe_in(
            &filter_input,
            window,
            |this, input, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.state.set_filter(input.read(cx).value().to_string());
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            },
        );
        let list_focus = cx.focus_handle();
        let state = ScummvmPickerState::new(plan, existing);
        let rows = state
            .items
            .iter()
            .map(|item| RowDisplay {
                title: item.entry.title.clone().into(),
                target: item.entry.target.clone().into(),
                tags_text: item.entry.tags.join(" · ").into(),
                short_path: shorten_home_path(&item.entry.path).into(),
                full_path: item.entry.path.display().to_string().into(),
            })
            .collect();
        Self {
            state,
            rows,
            cached_sizes: (0, gpui_kit::px(0.), Rc::new(Vec::new())),
            filter_input,
            list_focus,
            scroll: VirtualListScrollHandle::new(),
            importing: false,
            lang: LanguageStamp::new(),
            on_done,
            _sub: sub,
        }
    }

    fn row_sizes(&mut self, len: usize, row_h: Pixels) -> Rc<Vec<Size<Pixels>>> {
        if self.cached_sizes.0 != len || self.cached_sizes.1 != row_h {
            self.cached_sizes = (
                len,
                row_h,
                Rc::new((0..len).map(|_| size(gpui_kit::px(0.), row_h)).collect()),
            );
        }
        Rc::clone(&self.cached_sizes.2)
    }

    fn sync_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lang.changed() {
            let ph = t("manage.scummvm_import.filter_placeholder");
            self.filter_input
                .update(cx, |s, cx| s.set_placeholder(ph, window, cx));
        }
    }

    fn on_list_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        match ev.keystroke.key.as_str() {
            "up" => {
                if self.state.move_focus(-1) {
                    if let Some(pos) = self.state.focused_visible {
                        self.scroll.scroll_to_item(pos, ScrollStrategy::Nearest);
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }
            "down" => {
                if self.state.move_focus(1) {
                    if let Some(pos) = self.state.focused_visible {
                        self.scroll.scroll_to_item(pos, ScrollStrategy::Nearest);
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }
            "space" | "enter" if self.state.toggle_focused() => {
                cx.stop_propagation();
                cx.notify();
            }
            "escape" => {
                cx.stop_propagation();
                window.close_dialog(cx);
            }
            _ => {}
        }
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        let items = self.state.selected_upsert_items();
        if items.is_empty() {
            return;
        }
        let Some(store) = crate::emulation_store(cx) else {
            notify_error(
                t_args("manage.importers.failed", &[("launcher", "ScummVM")]),
                &anyhow::anyhow!("Emulation store is not available"),
                window,
                cx,
            );
            return;
        };
        self.importing = true;
        cx.notify();
        let task = irori_ui::run(cx, async move { store.upsert_scummvm_entries(items).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.importing = false;
                match result {
                    Ok(report) => {
                        irori_ui::models::refresh_library(false, cx);
                        let cb = this.on_done.borrow_mut().take();
                        window.close_dialog(cx);
                        if let Some(cb) = cb {
                            window.defer(cx, move |w, cx| cb(Some(report), w, cx));
                        }
                    }
                    Err(e) => {
                        notify_error(
                            t_args("manage.importers.failed", &[("launcher", "ScummVM")]),
                            &e,
                            window,
                            cx,
                        );
                        cx.notify();
                    }
                }
            }) {
                tracing::debug!("ScummVM import dialog closed before upsert finished: {e:#}");
            }
        })
        .detach();
    }

    fn header_summary(&self) -> SharedString {
        let total = self.state.items.len();
        let missing = self.state.missing_total();
        match (total, missing) {
            (0, _) => SharedString::default(),
            (1, 0) => t("manage.scummvm_import.found_one"),
            (n, 0) => t_args(
                "manage.scummvm_import.found_other",
                &[("count", &n.to_string())],
            ),
            (1, m) => t_args(
                "manage.scummvm_import.found_unavailable_one",
                &[("missing", &m.to_string())],
            ),
            (n, m) => t_args(
                "manage.scummvm_import.found_unavailable_other",
                &[("count", &n.to_string()), ("missing", &m.to_string())],
            ),
        }
    }

    fn cta_label(counts: ScummvmSelectionCounts) -> SharedString {
        let actionable = counts.actionable();
        if counts.selected == 0 {
            t("manage.scummvm_import.cta.import")
        } else if actionable == 0 {
            t("manage.scummvm_import.cta.no_changes")
        } else if counts.new_count > 0 && counts.updated_count == 0 {
            if counts.new_count == 1 {
                t("manage.scummvm_import.cta.import_one")
            } else {
                t_args(
                    "manage.scummvm_import.cta.import_other",
                    &[("count", &counts.new_count.to_string())],
                )
            }
        } else if counts.new_count == 0 && counts.updated_count > 0 {
            if counts.updated_count == 1 {
                t("manage.scummvm_import.cta.update_one")
            } else {
                t_args(
                    "manage.scummvm_import.cta.update_other",
                    &[("count", &counts.updated_count.to_string())],
                )
            }
        } else {
            t_args(
                "manage.scummvm_import.cta.apply_other",
                &[("count", &actionable.to_string())],
            )
        }
    }

    fn render_rows(
        &self,
        visible: &[usize],
        range: Range<usize>,
        row_h: Pixels,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let warn_fg = legible(c.warning, &[c.bg, cx.theme().popover], TEXT_CONTRAST, cx);
        let info_fg = legible(c.info, &[c.bg, cx.theme().popover], TEXT_CONTRAST, cx);
        let wash = hover_wash(cx);
        let importing = self.importing;

        range
            .filter_map(|vis_pos| {
                let item_idx = *visible.get(vis_pos)?;
                let item = self.state.items.get(item_idx)?;
                let display = self.rows.get(item_idx)?;
                let focused = self.state.focused_visible == Some(vis_pos);
                let checked = item.selected;
                let missing = !item.entry.path_exists;
                let tags_text = display.tags_text.clone();
                let short_path = display.short_path.clone();
                let full_path = display.full_path.clone();

                let badge: Option<AnyElement> = if missing {
                    let tip = t("manage.scummvm_import.badge.folder_missing_tip");
                    Some(
                        div()
                            .id(SharedString::from(format!("scumm-miss-badge-{item_idx}")))
                            .flex_shrink_0()
                            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                            .child(
                                Tag::warning()
                                    .xsmall()
                                    .rounded_full()
                                    .child(t("manage.scummvm_import.badge.folder_missing")),
                            )
                            .into_any_element(),
                    )
                } else if item.status == ScummvmEntryStatus::FolderMoved {
                    let tip = t("manage.scummvm_import.badge.folder_moved_tip");
                    Some(
                        div()
                            .id(SharedString::from(format!("scumm-moved-badge-{item_idx}")))
                            .flex_shrink_0()
                            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .text_xs()
                                    .font_semibold()
                                    .bg(c.info.opacity(0.14))
                                    .border_1()
                                    .border_color(c.info.opacity(0.36))
                                    .text_color(info_fg)
                                    .child(t("manage.scummvm_import.badge.folder_moved")),
                            )
                            .into_any_element(),
                    )
                } else if item.status == ScummvmEntryStatus::AlreadyImported {
                    Some(
                        Tag::secondary()
                            .xsmall()
                            .rounded_full()
                            .flex_shrink_0()
                            .child(t("manage.scummvm_import.badge.in_library"))
                            .into_any_element(),
                    )
                } else {
                    None
                };

                let row = h_flex()
                    .id(SharedString::from(format!("scummvm-row-{item_idx}")))
                    .debug_selector(move || format!("scummvm-row-{item_idx}"))
                    .keyboard_focusable(cx)
                    .w_full()
                    .h(row_h)
                    .px_3()
                    .gap_3()
                    .items_center()
                    .flex_nowrap()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(if focused {
                        cx.theme().ring
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .when(focused, |d| d.bg(cx.theme().list_active))
                    .when(!focused, |d| d.hover(move |s| s.bg(wash)))
                    .when(missing, |d| d.opacity(0.88))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !this.importing {
                            this.state.focused_visible = Some(vis_pos);
                            this.state.toggle(item_idx);
                            window.focus(&this.list_focus, cx);
                            cx.notify();
                        }
                    }))
                    .child(
                        Checkbox::new(SharedString::from(format!("scummvm-cb-{item_idx}")))
                            .checked(checked)
                            .disabled(importing)
                            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                if !this.importing
                                    && let Some(row) = this.state.items.get_mut(item_idx)
                                {
                                    this.state.focused_visible = Some(vis_pos);
                                    row.selected = *on;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .justify_center()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .truncate()
                                    .child(display.title.clone()),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_nowrap()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .max_w(rems(13.0))
                                            .flex_shrink_0()
                                            .truncate()
                                            .child(display.target.clone()),
                                    )
                                    .when(!tags_text.is_empty(), |r| {
                                        r.child(div().flex_shrink_0().child("·")).child(
                                            div()
                                                .max_w(rems(10.0))
                                                .flex_shrink_0()
                                                .truncate()
                                                .child(tags_text),
                                        )
                                    })
                                    .child(div().flex_shrink_0().child("·"))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "scummvm-path-{item_idx}"
                                            )))
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(if missing { warn_fg } else { c.muted })
                                            .tooltip(move |w, cx| {
                                                Tooltip::new(full_path.clone()).build(w, cx)
                                            })
                                            .child(short_path),
                                    ),
                            ),
                    )
                    .children(badge);

                Some(row.into_any_element())
            })
            .collect()
    }

    fn render_footer(&self, entity: Entity<Self>, cx: &App) -> AnyElement {
        let c = UiColors::of(cx);
        let warn_fg = legible(c.warning, &[c.bg, cx.theme().popover], TEXT_CONTRAST, cx);
        let empty = self.state.is_empty_config();
        let counts = self.state.selection_counts();

        let cancel_label = if empty {
            t("manage.scummvm_import.close")
        } else {
            t("manage.scummvm_import.cancel")
        };
        let cancel_btn = Button::new("scummvm-import-cancel")
            .ghost()
            .rounded_full()
            .disabled(self.importing)
            .label(cancel_label)
            .on_click(|_, window, cx| window.close_dialog(cx));

        let mut actions: Vec<AnyElement> = vec![cancel_btn.into_any_element()];
        if !empty {
            let confirm_view = entity.clone();
            let confirm_btn = Button::new("scummvm-import-confirm")
                .debug_selector(|| "scummvm-import-confirm".into())
                .primary()
                .rounded_full()
                .loading(self.importing)
                .disabled(self.importing || counts.actionable() == 0)
                .label(Self::cta_label(counts))
                .on_click(move |_, window, cx| {
                    confirm_view.update(cx, |this, cx| this.confirm(window, cx));
                });
            actions.push(confirm_btn.into_any_element());
        }

        let warning = match counts.missing_count {
            0 => None,
            1 => Some(t("manage.scummvm_import.selected_missing_one")),
            n => Some(t_args(
                "manage.scummvm_import.selected_missing_other",
                &[("count", &n.to_string())],
            )),
        };

        let right = DialogFooter::new().flex_shrink_0().children(actions);
        match warning {
            Some(msg) => h_flex()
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
                        .text_color(warn_fg)
                        .child(msg),
                )
                .child(right)
                .into_any_element(),
            None => right.w_full().into_any_element(),
        }
    }
}

impl Focusable for ScummvmImportDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.list_focus.clone()
    }
}

impl Render for ScummvmImportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_placeholder(window, cx);
        register_zone(ZoneSlot::Content, &self.list_focus, window, cx);
        let c = UiColors::of(cx);

        if self.state.is_empty_config() {
            return v_flex()
                .id("scummvm-import-empty")
                .debug_selector(|| "scummvm-import-empty".into())
                .w_full()
                .py_8()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("manage.scummvm_import.empty_config")),
                );
        }

        let summary = self.header_summary();
        let scope_selected = self.state.scope_has_selected();
        let scope_actionable = self.state.scope_has_actionable();
        let toggle_label = if scope_selected {
            t("manage.scummvm_import.clear")
        } else if self.state.has_library_entries() {
            t("manage.scummvm_import.select_changes")
        } else {
            t("manage.scummvm_import.select_all")
        };

        let toolbar = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .flex_nowrap()
            .child(
                capsule_input_shell(cx)
                    .flex_1()
                    .min_w_0()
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
                    ),
            )
            .child(
                Button::new("scummvm-import-toggle-all")
                    .debug_selector(|| "scummvm-import-toggle-all".into())
                    .small()
                    .outline()
                    .rounded_full()
                    .flex_shrink_0()
                    .disabled(self.importing || (!scope_selected && !scope_actionable))
                    .label(toggle_label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.toggle_scope_selection();
                        cx.notify();
                    })),
            );

        let visible = self.state.visible_rc();
        let rem = window.rem_size();
        let row_h = rem * ROW_HEIGHT_REMS;
        let max_list_h = (visible_size(window).height - rem * 18.0)
            .max(rem * 10.0)
            .min(rem * LIST_MAX_REMS);
        let list_h = (row_h * (visible.len().max(1) as f32)).min(max_list_h);

        let list_body: AnyElement = if visible.is_empty() {
            div()
                .w_full()
                .py_8()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(c.muted)
                .child(t("manage.scummvm_import.no_match"))
                .into_any_element()
        } else {
            let sizes = self.row_sizes(visible.len(), row_h);
            let vis_for_render = Rc::clone(&visible);
            v_virtual_list(
                cx.entity(),
                "scummvm-import-list",
                sizes,
                move |this, range, _, cx| this.render_rows(&vis_for_render, range, row_h, cx),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };

        v_flex()
            .id("scummvm-import-dialog")
            .debug_selector(|| "scummvm-import-dialog".into())
            .w_full()
            .gap_3()
            .child(div().text_xs().text_color(c.muted).child(summary))
            .child(toolbar)
            .child(
                surface_box(cx)
                    .id("scummvm-import-list-box")
                    .track_focus(&self.list_focus)
                    .on_key_down(cx.listener(Self::on_list_key_down))
                    .w_full()
                    .h(list_h)
                    .p_1p5()
                    .overflow_hidden()
                    .child(list_body),
            )
    }
}
