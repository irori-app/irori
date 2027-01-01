//! Recover the shared runtime without modifying extension grants or toggles.
use super::*;
use gpui_kit::{ClipboardItem, SharedString};
use irori_extensions::{ExtensionManifest, ext_host::HostFailure};
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _};

pub(crate) fn destinations(manifest: &ExtensionManifest) -> String {
    let mut parts = Vec::<SharedString>::new();
    let p = &manifest.permissions;
    for slot in &p.ui_slots {
        match slot.as_str() {
            "game_page_section" => parts.push(t("ui.notify.action_game_page")),
            "game_card_badge" => parts.push(t("shell.nav.library")),
            "sidebar_page" => parts.push(t("settings.addons.runtime.sidebar")),
            _ => {}
        }
    }
    let has = |id: &str| manifest.events.declared().any(|e| e == id);
    if has("collection.filter") {
        parts.push(t("settings.addons.workshop.collections"));
    }
    if has("feed.items") {
        parts.push(t("game.info.tab_news"));
    }
    if has("artwork.search") {
        parts.push(t("addons.scene.block.library.meta_fetch.section_artwork"));
    }
    if has("metadata.resolve") {
        parts.push(t("settings.addons.perm.metadata_write"));
    }
    if p.store_adapter {
        parts.push(t("settings.addons.kind.store_adapter"));
    }
    if p.pre_launch_hook {
        parts.push(t("settings.addons.perm.pre_launch_hook"));
    }
    if parts.is_empty() {
        return manifest.id.clone();
    }
    parts
        .iter()
        .map(|s| s.as_ref())
        .collect::<Vec<&str>>()
        .join(" · ")
}

impl AddonsView {
    pub(super) fn runtime_notice(&self, issue: HostFailure, cx: &mut Context<Self>) -> AnyElement {
        let message = match issue {
            HostFailure::Missing => t("settings.addons.runtime.missing"),
            _ => t("settings.addons.runtime.startup"),
        };
        let retry = cx.entity().downgrade();
        let probe = CapsuleBtn::outline("addons-host-retry", t("manage.addons.catalog.retry"))
            .with_icon(IconName::RefreshCw)
            .off(self.checking)
            .on_press(move |_, w, cx| {
                if let Some(view) = retry.upgrade() {
                    view.update(cx, |this, cx| this.recheck(w, cx));
                }
            });
        let copy = CapsuleBtn::outline("addons-host-copy", t("manage.addons.details.copy"))
            .with_icon(IconName::Copy)
            .on_press(move |_, w, cx| {
                let info = serde_json::json!({
                    "version": env!("CARGO_PKG_VERSION"),
                    "platform": std::env::consts::OS,
                    "failure": issue
                });
                cx.write_to_clipboard(ClipboardItem::new_string(info.to_string()));
                irori_ui::toast::notify_success(t("ui.logs.copied"), w, cx);
            });
        v_flex()
            .w_full()
            .gap_2()
            .child(status_banner(
                "addons-runtime".into(),
                IconName::ShieldAlert,
                PillTone::Warning,
                message,
                None,
                cx,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(probe)
                    .child(copy)
                    .child(crate::help::button(crate::help::Topic::Recovery)),
            )
            .into_any_element()
    }

    fn recheck(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.checking || self.snapshot.suppressed {
            return;
        }
        self.checking = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.ext_host.check_host().await });
        cx.spawn_in(w, async move |this, cx| {
            let ok = task.await.is_ok();
            if let Err(err) = cx.update(|w, cx| {
                if ok {
                    crate::slot_host::invalidate_slots(cx);
                    crate::ext_collections::retry(cx);
                    super::notify_inventory_changed(cx);
                    irori_ui::toast::notify_success(t("settings.addons.runtime.ready"), w, cx);
                }
                if let Some(view) = this.upgrade() {
                    view.update(cx, |s, cx| {
                        s.checking = false;
                        cx.notify();
                    });
                }
            }) {
                tracing::debug!(%err,"extension diagnostics closed");
            }
        })
        .detach();
    }
}
