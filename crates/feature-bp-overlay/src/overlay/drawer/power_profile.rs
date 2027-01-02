//! Live system power profile control (`Power Saver`, `Balanced`, `Performance`)
//! for the in-game overlay drawer.

use gpui_kit::assets::IconName;
use gpui_kit::{Context, SharedString};
use irori_services::power_profiles::{PowerProfile, PowerProfileState};
use irori_ui::i18n::t;

use super::OverlayDrawerView;
use super::rows::DrawerRowSpec;

#[derive(Default)]
pub(super) struct PowerProfileUiState {
    pub(super) state: Option<PowerProfileState>,
    writing: bool,
    generation: u64,
}

fn power_profile_label(profile: PowerProfile) -> SharedString {
    match profile {
        PowerProfile::PowerSaver => t("bigpicture.overlay.drawer.power_saver"),
        PowerProfile::Balanced => t("bigpicture.overlay.drawer.power_balanced"),
        PowerProfile::Performance => t("bigpicture.overlay.drawer.power_performance"),
    }
}

impl OverlayDrawerView {
    pub(super) fn power_profile_available(&self) -> bool {
        self.power_profile
            .state
            .as_ref()
            .is_some_and(|s| s.available.len() > 1)
    }

    pub(super) fn refresh_power_profile(&mut self, cx: &mut Context<Self>) {
        if self.power_profile.writing {
            return;
        }
        let b = irori_ui::backend(cx);
        self.power_profile.generation = self.power_profile.generation.wrapping_add(1);
        let generation = self.power_profile.generation;
        let task = irori_ui::state::run_infallible(cx, async move { b.hw.power_profile().await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                if generation != this.power_profile.generation || this.power_profile.writing {
                    return;
                }
                let focus = this.focused_item(cx);
                this.power_profile.state = result.flatten();
                this.restore_focus(focus, cx);
                cx.notify();
            }) {
                tracing::debug!(?err, "overlay drawer closed before power profile loaded");
            }
        })
        .detach();
    }

    pub(super) fn step_power_profile(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.power_profile.writing {
            return;
        }
        let Some(next) = self
            .power_profile
            .state
            .as_ref()
            .and_then(|s| s.step(delta))
        else {
            self.refresh_power_profile(cx);
            return;
        };
        let b = irori_ui::backend(cx);
        self.power_profile.writing = true;
        self.power_profile.generation = self.power_profile.generation.wrapping_add(1);
        let task = irori_ui::run(cx, async move { b.hw.set_power_profile(next).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                this.power_profile.writing = false;
                let focus = this.focused_item(cx);
                match result {
                    Ok(confirmed) => {
                        this.power_profile.state = Some(confirmed);
                        this.status_banner = None;
                    }
                    Err(err) => {
                        tracing::debug!(?err, "overlay power profile change rejected");
                        this.set_status(t("bigpicture.quick.live_failed"), true, cx);
                        this.refresh_power_profile(cx);
                    }
                }
                this.restore_focus(focus, cx);
                cx.notify();
            }) {
                tracing::debug!(?err, "overlay drawer closed before power profile updated");
            }
        })
        .detach();
    }

    pub(super) fn power_profile_row_spec(&self) -> DrawerRowSpec {
        let value = self
            .power_profile
            .state
            .as_ref()
            .map(|s| power_profile_label(s.active))
            .unwrap_or_else(|| t("bigpicture.overlay.output_unavailable"));
        DrawerRowSpec::stepper(
            "ov-power-profile",
            IconName::Zap,
            t("bigpicture.overlay.drawer.power_profile"),
            value,
        )
    }
}
