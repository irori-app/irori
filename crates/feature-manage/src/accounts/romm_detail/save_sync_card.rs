//! Save sync configuration card inside [`super::RommDetailPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div,
};
use irori_settings_schema::AppSettings;
use irori_ui::components::{CapsuleBtn, Pill, PillTone, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::RommStatusSnapshot;
use irori_ui::theme::UiColors;

use crate::common::{backend_op, card, info_tip, notify_error, notify_success};

use super::super::widgets::{card_header, card_title};
use super::RommDetailPanel;

impl RommDetailPanel {
    pub(super) fn set_save_sync_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        let emu = crate::emulation_store(cx);
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.romm_save_sync = on);
            if let Some(emu) = emu {
                emu.reload_romm_visibility();
            }
        });
        cx.notify();
    }

    pub(super) fn set_sync_states_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.romm_sync_states = on);
        });
        cx.notify();
    }

    pub(super) fn sync_pending_saves(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_romm_op(
            |s| &mut s.syncing_pending_saves,
            window,
            cx,
            |emu, cx| irori_ui::run(cx, async move { emu.sync_pending_romm_saves().await }),
            |_, result, window, cx| match result {
                Ok(report) => {
                    let msg = if report.conflicts == 0 && report.failed == 0 {
                        if report.synced == 1 {
                            t("manage.romm.save_sync.sync_pending_done_one")
                        } else {
                            t_args(
                                "manage.romm.save_sync.sync_pending_done_other",
                                &[("synced", &report.synced.to_string())],
                            )
                        }
                    } else {
                        t_args(
                            "manage.romm.save_sync.sync_pending_partial",
                            &[
                                ("synced", &report.synced.to_string()),
                                ("conflicts", &report.conflicts.to_string()),
                                ("failed", &report.failed.to_string()),
                            ],
                        )
                    };
                    notify_success(msg, window, cx);
                }
                Err(err) => notify_error(
                    t("manage.romm.save_sync.sync_pending_failed"),
                    &err,
                    window,
                    cx,
                ),
            },
        );
    }

    fn render_toggle_row(
        ids: (&'static str, &'static str),
        copy: (SharedString, SharedString),
        bold: bool,
        checked: bool,
        on_toggle: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, tip_id) = ids;
        let (label, tip) = copy;
        let label_el = div().text_sm().truncate().when(bold, |d| d.font_medium());
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .child(label_el.child(label))
                    .child(info_tip(tip_id, tip, cx)),
            )
            .child(Switch::new(id).checked(checked).on_click(cx.listener(
                move |this, val: &bool, _, cx| {
                    on_toggle(this, *val, cx);
                },
            )))
            .into_any_element()
    }

    fn render_device_row(status: &RommStatusSnapshot, cx: &Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let text: SharedString = match status.device_id.as_deref().filter(|s| !s.is_empty()) {
            Some(_) if !status.device_name.trim().is_empty() => t_args(
                "manage.romm.save_sync.device_registered",
                &[("device", status.device_name.trim())],
            ),
            Some(id) => t_args("manage.romm.save_sync.device_registered", &[("device", id)]),
            None => t("manage.romm.save_sync.device_unregistered"),
        };
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(c.muted)
                    .truncate()
                    .child(text),
            )
            .when_some(
                status.device_id.as_deref().filter(|s| !s.is_empty()),
                |row, id| {
                    let short: String = id.chars().take(8).collect();
                    row.child(div().flex_shrink_0().child(Pill::neutral(short.into())))
                },
            )
            .into_any_element()
    }

    fn render_pending_row(&self, pending: usize, cx: &mut Context<Self>) -> AnyElement {
        let label = if pending == 1 {
            t("manage.romm.save_sync.pending_one")
        } else {
            t_args(
                "manage.romm.save_sync.pending_other",
                &[("count", &pending.to_string())],
            )
        };
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().warning)
                    .truncate()
                    .child(label),
            )
            .child(div().flex_shrink_0().child(CapsuleBtn {
                size: Size::Small,
                icon: Some(IconName::RefreshCw),
                loading: self.syncing_pending_saves,
                disabled: self.syncing_pending_saves,
                on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                    this.sync_pending_saves(window, cx);
                }))),
                ..CapsuleBtn::outline(
                    "romm-sync-pending-saves",
                    t("manage.romm.save_sync.sync_pending"),
                )
            }))
            .into_any_element()
    }

    pub(super) fn render_save_sync_card(
        &self,
        app: &AppSettings,
        status: &RommStatusSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let save_sync_on = app.romm_save_sync;
        let enable_row = Self::render_toggle_row(
            ("romm-save-sync-switch", "romm-save-sync-tip"),
            (
                t("manage.romm.save_sync.enable"),
                t("manage.romm.save_sync.enable_tip"),
            ),
            true,
            save_sync_on,
            Self::set_save_sync_enabled,
            cx,
        );
        let states_row = save_sync_on.then(|| {
            Self::render_toggle_row(
                ("romm-sync-states-switch", "romm-sync-states-tip"),
                (
                    t("manage.romm.save_sync.states"),
                    t("manage.romm.save_sync.states_tip"),
                ),
                false,
                app.romm_sync_states,
                Self::set_sync_states_enabled,
                cx,
            )
        });
        let device_line = save_sync_on.then(|| Self::render_device_row(status, cx));
        let pending_row = (save_sync_on && status.pending_save_uploads > 0)
            .then(|| self.render_pending_row(status.pending_save_uploads, cx));
        let scope_banner = (save_sync_on && status.save_sync_scope_error).then(|| {
            status_banner(
                "romm-save-sync-scope-error".into(),
                IconName::ShieldAlert,
                PillTone::Warning,
                t("manage.romm.save_sync.scope_error"),
                None,
                cx,
            )
        });

        card(cx)
            .id("romm-save-sync-card")
            .debug_selector(|| "romm-save-sync-card".into())
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(card_header(
                        card_title(t("manage.romm.save_sync.title"), None, cx),
                        None,
                    ))
                    .child(enable_row)
                    .children(states_row)
                    .children(device_line)
                    .children(pending_row)
                    .children(scope_banner),
            )
            .into_any_element()
    }
}
