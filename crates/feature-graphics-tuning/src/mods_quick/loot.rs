//! The LOOT buttons of a Bethesda game: sort the plugins, or drop the sort.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _};
use gpui_kit::{AnyElement, Context, IntoElement as _, Window};
use irori_services_mods::ModsServiceExt as _;
use irori_services_mods::ModsView;
use irori_ui::i18n::{t, t_args};
use irori_ui::toast::Toast;
use irori_ui::{backend, run};

use super::ModsQuickPanel;
use irori_ui::settings_widgets::CAPSULE_RADIUS;

impl ModsQuickPanel {
    /// The sort button and, while sorted, the reset button.
    pub(super) fn render_loot(
        &self,
        view: &ModsView,
        running: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(sorted) = view.plugins_sorted else {
            return Vec::new();
        };
        let locked = running || self.mutating;
        let mut buttons = Vec::new();
        if sorted {
            buttons.push(
                Button::new("mq-loot-reset")
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .disabled(locked)
                    .label(t("settings.mods_quick.loot_reset"))
                    .on_click(cx.listener(|this, _, w, cx| this.reset_loot_order(w, cx)))
                    .into_any_element(),
            );
        }
        buttons.push(
            Button::new("mq-loot-sort")
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::ArrowDownUp)
                .tooltip(t("settings.mods_quick.loot_sort_tip"))
                .disabled(locked)
                .label(t("settings.mods_quick.loot_sort"))
                .on_click(cx.listener(|this, _, w, cx| this.sort_with_loot(w, cx)))
                .into_any_element(),
        );
        buttons
    }

    fn sort_with_loot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mutating {
            return;
        }
        let (b, id) = (backend(cx).clone(), self.id.clone());
        let task = run(cx, async move { b.sort_plugins(&id).await });
        self.finish_loot(task, window, cx);
    }

    fn reset_loot_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mutating {
            return;
        }
        let (b, id) = (backend(cx).clone(), self.id.clone());
        let task = run(
            cx,
            async move { b.reset_plugin_order(&id).await.map(|()| 0) },
        );
        self.finish_loot(task, window, cx);
    }

    /// Wait for a sort or reset (`0` sorted plugins) and show the result.
    fn finish_loot(
        &mut self,
        task: irori_ui::BackendTask<anyhow::Result<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mutating = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, w, cx| {
                this.mutating = false;
                match result {
                    Ok(0) => {}
                    Ok(count) => w.push_notification(
                        Toast::success(t_args(
                            "settings.mods_quick.loot_sorted",
                            &[("count", &count.to_string())],
                        ))
                        .build(cx),
                        cx,
                    ),
                    Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
                }
                this.reload(w, cx);
            })
            .ok();
        })
        .detach();
    }
}
