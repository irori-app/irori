//! Modal dialog for "Copy settings from…" source selection and the shared
//! per-game diff preview with 1-click Undo.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_services::{
    CopySourceGame, GameSettingsExport, GameSettingsImportPlan, GameSettingsUndoSnapshot,
};

use irori_ui::components::{Pill, PillTone, capsule_input_shell, clamped_modal_height};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::{backend, run_infallible};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hover_wash;
use irori_ui::theme::UiColors;

pub(super) enum TransferStage {
    PickSource {
        sources: Option<Vec<CopySourceGame>>,
        selected: usize,
    },
    LoadingPreview,
    Preview {
        source_label: String,
        plans: Vec<GameSettingsImportPlan>,
        show_skipped: bool,
        can_go_back: bool,
        applying: bool,
    },
}

/// Modal view handling both "Copy settings from…" source selection and the
/// shared per-game diff preview.
pub(super) struct SettingsTransferDialog {
    focus: FocusHandle,
    scroll: ScrollHandle,
    targets: Vec<GameId>,
    search: Entity<InputState>,
    cached_sources: Option<Vec<CopySourceGame>>,
    pub(super) stage: TransferStage,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for SettingsTransferDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SettingsTransferDialog {
    pub(super) fn new_copy_picker(
        targets: Vec<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("ui.settings_transfer.search_placeholder"))
        });
        let sub = cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change)
                    && let TransferStage::PickSource { selected, .. } = &mut this.stage
                {
                    *selected = 0;
                    cx.notify();
                } else if matches!(event, InputEvent::PressEnter { .. }) {
                    this.confirm_selected_source(window, cx);
                }
            },
        );
        let b = backend(cx);
        let exclude = targets.clone();
        let task = run_infallible(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || b2.copy_settings_sources(&exclude))
                .await
                .unwrap_or_default()
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(sources) = task.await else {
                return;
            };
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.cached_sources = Some(sources.clone());
                if let TransferStage::PickSource { sources: slot, .. } = &mut this.stage {
                    *slot = Some(sources);
                }
                this.search.update(cx, |s, cx| s.focus(window, cx));
                cx.notify();
            }) {
                tracing::debug!("copy sources dialog closed before load: {e:#}");
            }
        })
        .detach();
        Self {
            focus,
            scroll: ScrollHandle::new(),
            targets,
            search,
            cached_sources: None,
            stage: TransferStage::PickSource {
                sources: None,
                selected: 0,
            },
            _subscriptions: vec![sub],
        }
    }

    pub(super) fn new_import_preview(
        targets: Vec<GameId>,
        source_label: String,
        export: GameSettingsExport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let search = cx.new(|cx| InputState::new(window, cx));
        let mut this = Self {
            focus,
            scroll: ScrollHandle::new(),
            targets,
            search,
            cached_sources: None,
            stage: TransferStage::LoadingPreview,
            _subscriptions: Vec::new(),
        };
        this.load_preview_from_export(source_label, export, false, window, cx);
        this
    }

    fn filtered_sources(&self, cx: &App) -> Vec<CopySourceGame> {
        let TransferStage::PickSource {
            sources: Some(list),
            ..
        } = &self.stage
        else {
            return Vec::new();
        };
        let query = self.search.read(cx).value().trim().to_lowercase();
        filter_copy_sources(list, &query)
    }

    fn confirm_selected_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let TransferStage::PickSource { selected, .. } = self.stage else {
            return;
        };
        let visible = self.filtered_sources(cx);
        let Some(chosen) = visible.get(selected).cloned() else {
            return;
        };
        self.select_copy_source(chosen, window, cx);
    }

    fn select_copy_source(
        &mut self,
        source: CopySourceGame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source_label = source.title.clone();
        self.stage = TransferStage::LoadingPreview;
        cx.notify();
        let b = backend(cx);
        let targets = self.targets.clone();
        let source_id = source.id;
        let task = run_infallible(cx, async move {
            b.plan_copy_game_settings(&source_id, &targets).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(plans) = task.await else {
                return;
            };
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.stage = TransferStage::Preview {
                    source_label,
                    plans,
                    show_skipped: false,
                    can_go_back: true,
                    applying: false,
                };
                this.focus.focus(window, cx);
                cx.notify();
            }) {
                tracing::debug!("copy preview dialog closed before load: {e:#}");
            }
        })
        .detach();
    }

    fn load_preview_from_export(
        &mut self,
        source_label: String,
        export: GameSettingsExport,
        can_go_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let targets = self.targets.clone();
        let task = run_infallible(cx, async move {
            b.plan_game_settings_import(&targets, &export).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(plans) = task.await else {
                return;
            };
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.stage = TransferStage::Preview {
                    source_label,
                    plans,
                    show_skipped: false,
                    can_go_back,
                    applying: false,
                };
                this.focus.focus(window, cx);
                cx.notify();
            }) {
                tracing::debug!("import preview dialog closed before load: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = TransferStage::PickSource {
            sources: self.cached_sources.clone(),
            selected: 0,
        };
        self.search.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub(super) fn apply_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let TransferStage::Preview {
            plans, applying, ..
        } = &mut self.stage
        else {
            return;
        };
        if *applying {
            return;
        }
        let plans = plans.clone();
        *applying = true;
        cx.notify();
        let b = backend(cx);
        let task = run_infallible(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || b2.apply_game_settings_plans(&plans))
                .await
                .unwrap_or_default()
        });
        window
            .spawn(cx, async move |cx| {
                let Some(summary) = task.await else {
                    return;
                };
                if let Err(e) = cx.update(|window, cx| {
                    window.close_dialog(cx);
                    if summary.updated_games > 0 {
                        let message = if summary.updated_games == 1 {
                            if summary.changed_fields == 1 {
                                t("ui.settings_transfer.applied_single_one")
                            } else {
                                t_args(
                                    "ui.settings_transfer.applied_single_other",
                                    &[("count", &summary.changed_fields.to_string())],
                                )
                            }
                        } else {
                            t_args(
                                "ui.settings_transfer.applied_many",
                                &[
                                    ("games", &summary.updated_games.to_string()),
                                    ("count", &summary.changed_fields.to_string()),
                                ],
                            )
                        };
                        push_settings_undo_notification(message, summary.undo, window, cx);
                    }
                }) {
                    tracing::debug!("apply settings dialog update dropped: {e:#}");
                }
            })
            .detach();
    }

    fn on_key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.stage, TransferStage::PickSource { .. }) {
            let len = self.filtered_sources(cx).len();
            if len == 0 {
                return;
            }
            if let TransferStage::PickSource { selected, .. } = &mut self.stage {
                match e.keystroke.key.as_str() {
                    "down" => {
                        *selected = (*selected + 1) % len;
                        self.scroll.scroll_to_item(*selected);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "up" => {
                        *selected = if *selected == 0 {
                            len - 1
                        } else {
                            *selected - 1
                        };
                        self.scroll.scroll_to_item(*selected);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    // Only handle Enter when focus is on the dialog container itself;
                    // focused rows, buttons, and the search input handle their own Enter.
                    "enter" if self.focus.is_focused(window) => {
                        cx.stop_propagation();
                        self.confirm_selected_source(window, cx);
                    }
                    _ => {}
                }
            }
            return;
        }
        if let TransferStage::Preview {
            plans, applying, ..
        } = &self.stage
            && !*applying
            && self.focus.is_focused(window)
            && e.keystroke.key.as_str() == "enter"
            && plans.iter().any(|p| !p.changes.is_empty())
        {
            cx.stop_propagation();
            self.apply_preview(window, cx);
        }
    }

    fn render_pick_source(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let hover = hover_wash(cx);
        let TransferStage::PickSource {
            sources, selected, ..
        } = &self.stage
        else {
            return div().into_any_element();
        };
        let body: AnyElement = match sources {
            None => h_flex()
                .items_center()
                .justify_center()
                .gap_2()
                .py_6()
                .child(Spinner::new().small())
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("ui.settings_transfer.loading_sources")),
                )
                .into_any_element(),
            Some(all) if all.is_empty() => div()
                .py_6()
                .text_center()
                .text_sm()
                .text_color(c.muted)
                .child(t("ui.settings_transfer.no_sources"))
                .into_any_element(),
            Some(_) => {
                let visible = self.filtered_sources(cx);
                if visible.is_empty() {
                    div()
                        .py_6()
                        .text_center()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("ui.settings_transfer.no_search_match"))
                        .into_any_element()
                } else {
                    let selected_ix = *selected;
                    let rows = v_flex()
                        .id("copy-sources-scroll")
                        .w_full()
                        .max_h(clamped_modal_height(18.0, window))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(c.hairline)
                        .children(visible.into_iter().enumerate().map(|(ix, item)| {
                            let is_selected = ix == selected_ix;
                            let count_label = if item.override_count == 1 {
                                t("ui.settings_transfer.setting_count_one")
                            } else {
                                t_args(
                                    "ui.settings_transfer.setting_count_other",
                                    &[("count", &item.override_count.to_string())],
                                )
                            };
                            let pick_item = item.clone();
                            h_flex()
                                .id(ElementId::Name(format!("copy-source-{ix}").into()))
                                .keyboard_focusable(cx)
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .cursor_pointer()
                                .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
                                .when(is_selected, |r| r.bg(c.primary.opacity(0.12)))
                                .hover(move |s| s.bg(hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_copy_source(pick_item.clone(), window, cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .font_medium()
                                        .child(item.title),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .child(Pill::tonal(count_label, PillTone::Neutral)),
                                )
                        }));
                    rows.into_any_element()
                }
            }
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(
                capsule_input_shell(cx)
                    .px_3()
                    .py_1()
                    .child(
                        Icon::new(IconName::Search)
                            .xsmall()
                            .text_color(c.muted)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.search).small().appearance(false)),
                    ),
            )
            .child(body)
            .child(
                DialogFooter::new().child(
                    Button::new("settings-copy-cancel")
                        .ghost()
                        .rounded_full()
                        .label(t("ui.settings_transfer.cancel"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
            .into_any_element()
    }
}

impl Render for SettingsTransferDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let content = match &self.stage {
            TransferStage::PickSource { .. } => self.render_pick_source(window, cx),
            TransferStage::LoadingPreview => h_flex()
                .items_center()
                .justify_center()
                .gap_2()
                .py_6()
                .child(Spinner::new().small())
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("ui.settings_transfer.loading_preview")),
                )
                .into_any_element(),
            TransferStage::Preview { .. } => self.render_preview(window, cx),
        };
        v_flex()
            .w_full()
            .min_w_0()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(content)
    }
}

fn push_settings_undo_notification(
    message: SharedString,
    undo: GameSettingsUndoSnapshot,
    window: &mut Window,
    cx: &mut App,
) {
    window.push_notification(
        Notification::success(message)
            .action(move |_, _, cx| {
                let note = cx.entity().downgrade();
                let undo = undo.clone();
                Button::new("settings-transfer-undo")
                    .label(t("ui.settings_transfer.undo"))
                    .small()
                    .on_click(move |_, window, cx| {
                        let b = backend(cx);
                        let undo = undo.clone();
                        run_infallible(cx, async move {
                            let b2 = b.clone();
                            if let Err(e) = b
                                .spawn_blocking(move || b2.restore_game_settings_undo(&undo))
                                .await
                            {
                                tracing::warn!("undoing game settings transfer: {e:#}");
                            }
                        })
                        .detach();
                        if let Err(e) = note.update(cx, |n, cx| n.dismiss(window, cx)) {
                            tracing::debug!("dismissing settings undo toast: {e:#}");
                        }
                    })
            })
            .autohide(true),
        cx,
    );
}

/// Filter copy source candidates by case-insensitive substring on title.
pub(crate) fn filter_copy_sources(
    sources: &[CopySourceGame],
    query_lower: &str,
) -> Vec<CopySourceGame> {
    if query_lower.is_empty() {
        return sources.to_vec();
    }
    sources
        .iter()
        .filter(|s| s.title.to_lowercase().contains(query_lower))
        .cloned()
        .collect()
}
