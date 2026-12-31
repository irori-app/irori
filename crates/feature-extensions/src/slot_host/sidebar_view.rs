//! Sidebar slot page state. Only keep fields while their validated control exists.
use super::*;
use gpui_kit::component::scroll::ScrollableElement as _;
use irori_ui::components::action_button::{CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::layout::row_between;

pub(super) struct SidebarSlotPageView {
    pub(super) ext_id: String,
    pub(super) title: SharedString,
    pub(super) bridge: Option<Entity<bridge::Transfer>>,
    pub(super) fields:
        std::collections::HashMap<String, (String, Entity<gpui_kit::component::input::InputState>)>,
    pub(super) fields_rev: u64,
    pub(super) _data: Subscription,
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
    pub(super) fn dispatch_action(
        &mut self,
        action_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.try_global::<AppState>().is_none() || is_ext_suppressed(cx) {
            return;
        }
        if let Some(prev) = self.action_cancel.take() {
            prev.cancel();
        }
        let cancel = CancellationToken::new();
        self.action_cancel = Some(cancel.clone());

        commands::click(self.ext_id.clone(), action_id, cancel, window, cx);
    }
}

impl Render for SidebarSlotPageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .map(|sec| {
                let version=backend(cx).ext_host.extension_revision();
                if self.fields_rev!=version{ self.fields.clear();self.bridge=None;self.fields_rev=version; }
                if !self.fields.is_empty(){
                    let controls=sec.node.controls();
                    self.fields.retain(|key,(text,_)|controls.iter().any(|ctrl|matches!(ctrl,UiSlotNode::Input{action_id,label} if action_id==key && label==text)));
                }
                let mut position=0;
                self.panel(&sec.node,&mut position,window,cx)
            })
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
            move |_, _, cx| {
                crate::ext_collections::retry(cx);
                refresh_slot_now(UiSlotKind::SidebarPage, None, "", cx);
            },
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
                    .child(placement::controls(&self.ext_id, cx))
                    .child(content),
            )
    }
}
