//! Sidebar slot page view hosted by `slot_host`.

use std::sync::Arc;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::{
    Context, ElementId, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window, rems,
};
use irori_core::cmd_spec::CancellationToken;
use irori_extensions::ui_slot_runner::invoke_slot_action;
use irori_extensions::{CallCancelledError, RenderedSlotSection, UiSlotKind};
use irori_ui::components::action_button::{CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::ext_slot::{
    apply_ext_slot_feedback, ext_slot_action_handler, render_ext_slot_widget,
    restore_ext_slot_focus,
};
use irori_ui::components::layout::{heading_xs, muted_xs, row_between};
use irori_ui::components::ui_slot_node_to_widget;
use irori_ui::i18n::{t, t_args};
use irori_ui::state::AppState;
use irori_ui::{backend, run, toast};

use super::{
    build_slot_action_params, current_library_revision, ensure_sidebar_pages,
    has_potential_slot_extension, install_slot_host, is_ext_suppressed, refresh_slot_now,
};

pub(super) struct SidebarSlotPageView {
    pub(super) ext_id: String,
    pub(super) title: SharedString,
    pub(super) action_cancel: Option<CancellationToken>,
    pub(super) _sub: Subscription,
}

impl Drop for SidebarSlotPageView {
    fn drop(&mut self) {
        if let Some(token) = self.action_cancel.take() {
            token.cancel();
        }
    }
}

impl SidebarSlotPageView {
    fn dispatch_action(&mut self, action_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if cx.try_global::<AppState>().is_none() || is_ext_suppressed(cx) {
            return;
        }
        if let Some(prev) = self.action_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.action_cancel = Some(cancel.clone());

        let ext_id = self.ext_id.clone();
        let target_id = ext_id.clone();
        let host = Arc::clone(&backend(cx).ext_host);
        let params = build_slot_action_params(UiSlotKind::SidebarPage, &action_id, None);
        let previous = window.focused(cx);
        let guard = cancel.clone();
        let task = run(cx, async move {
            invoke_slot_action(host, target_id, UiSlotKind::SidebarPage, params, cancel).await
        });
        window
            .spawn(cx, async move |cx| {
                let res = task.await;
                if guard.is_cancelled() {
                    return;
                }
                if let Err(e) = cx.update(|w, cx| match res {
                    Ok(out) => {
                        apply_ext_slot_feedback(
                            out.copy_text,
                            out.notice,
                            t("manage.addons.slot.copied"),
                            w,
                            cx,
                        );
                        if let Some(node) = out.node {
                            let model = install_slot_host(cx);
                            model.update(cx, |m, cx| {
                                if m.cache.replace_section_node(
                                    UiSlotKind::SidebarPage,
                                    "",
                                    &ext_id,
                                    node,
                                ) {
                                    m.bump(cx);
                                    cx.refresh_windows();
                                }
                            });
                        }
                    }
                    Err(err) if !CallCancelledError::is_in(&err) => {
                        tracing::warn!(ext_id = %ext_id, error = %err, "extension ui.action failed");
                        let title = t_args("manage.addons.slot.action_failed", &[("ext", &ext_id)]);
                        restore_ext_slot_focus(previous.as_ref(), w, cx);
                        toast::notify_error(title, &err, w, cx);
                    }
                    Err(_) => {}
                }) {
                    tracing::debug!("sidebar slot action UI update dropped: {e:#}");
                }
            })
            .detach();
    }

    fn render_section(
        &self,
        section: &RenderedSlotSection,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let widget = ui_slot_node_to_widget(&section.node)?;
        let weak = cx.entity().downgrade();
        let cb = ext_slot_action_handler(move |action_id, window, cx| {
            if let Some(entity) = weak.upgrade() {
                entity.update(cx, |this, cx| this.dispatch_action(action_id, window, cx));
            }
        });
        Some(render_ext_slot_widget(
            &section.ext_id,
            &widget,
            Some(cb),
            cx,
        ))
    }
}

impl Render for SidebarSlotPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rev = current_library_revision(cx);
        let cached = if is_ext_suppressed(cx) {
            None
        } else {
            install_slot_host(cx)
                .read(cx)
                .cache
                .get_arc(UiSlotKind::SidebarPage, "", rev)
        };
        let loading = cached.is_none() && has_potential_slot_extension(UiSlotKind::SidebarPage, cx);
        if loading {
            ensure_sidebar_pages(cx);
        }
        let content = cached
            .as_deref()
            .and_then(|list| list.iter().find(|sec| sec.ext_id == self.ext_id))
            .and_then(|sec| self.render_section(sec, cx))
            .unwrap_or_else(|| {
                let msg = if loading {
                    t("shell.addons.slot.loading")
                } else {
                    t("shell.addons.slot.empty")
                };
                muted_xs(msg, cx).into_any_element()
            });
        let refresh = cap_btn_xs(
            ElementId::Name(format!("ext-sidebar-refresh-{}", self.ext_id).into()),
            CapsuleBtnVariant::Outline,
            None,
            t("shell.addons.slot.refresh"),
            move |_, _, cx| refresh_slot_now(UiSlotKind::SidebarPage, None, "", cx),
        );
        v_flex()
            .size_full()
            .overflow_y_scrollbar()
            .p(rems(1.25))
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(52.0))
                    .gap(rems(0.75))
                    .child(
                        row_between()
                            .child(heading_xs(self.title.clone(), cx))
                            .child(refresh),
                    )
                    .child(content),
            )
    }
}
