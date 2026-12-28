//! Actions for the performance overlay.
use super::*;
impl HudPanel {
    pub(in crate::hud::panel) fn remove_metric_action(
        &self,
        cx: &Context<Self>,
    ) -> Option<CapsuleBtn> {
        let field = self.inline_field?;
        let m = metric_for(field)?;
        let p = self.active_mangohud();
        if BAND_SPECS
            .iter()
            .flat_map(|b| b.3.iter().chain(b.4.iter()))
            .filter(|m| m.get(p))
            .take(2)
            .count()
            < 2
        {
            return None;
        }
        if matches!(m, Metric::GpuStats) && p.gpu_stats_locked()
            || matches!(m, Metric::CpuStats) && p.cpu_stats_locked()
        {
            return None;
        }
        Some(CapsuleBtn {
            on_click: Some(Box::new(cx.listener(move |this, _, w, cx| {
                this.edit_mangohud(w, cx, |p| {
                    m.set(p, false);
                    p.mark_custom()
                });

                this.close_inline(cx)
            }))),
            ..CapsuleBtn::outline("hud-remove-value", t("settings.common.remove"))
        })
    }
    pub(in crate::hud::panel) fn undo_metric(&self, cx: &Context<Self>) -> Option<CapsuleBtn> {
        self.undo_profile.as_ref()?;
        Some(CapsuleBtn {
            on_click: Some(Box::new(cx.listener(|this, _, w, cx| {
                if let Some((previous, inherited)) = this.undo_profile.take() {
                    this.slider_debounce = None;
                    this.close_inline(cx);
                    this.edit_mangohud(w, cx, |p| *p = *previous);
                    this.undo_profile = None;
                    if inherited {
                        this.set_game_mode(
                            irori_settings_schema::GameHudMode::InheritGlobal,
                            w,
                            cx,
                        );
                    }
                }
            }))),
            ..CapsuleBtn::outline("hud-undo-value", t("settings.mods_quick.undo"))
        })
    }

    pub(in crate::hud::panel) fn visible_counts(&self, cx: &gpui_kit::App) -> [(usize, usize); 4] {
        if !self.next_layout(cx) {
            return self.display.band_counts;
        }
        let p = self.active_mangohud();
        std::array::from_fn(|ix| {
            let spec = BAND_SPECS[ix];
            let mut result = (0, 0);
            for &m in spec.3.iter().chain(spec.4) {
                let wine = !matches!(
                    self.scope,
                    HudPanelScope::PerGame {
                        is_native_linux: true,
                        ..
                    }
                );
                if supported_metric(m, true) && gate_allows(m.gate(), wine, false, false, m.get(p))
                {
                    result.1 += 1;
                    result.0 += usize::from(match m {
                        Metric::GpuStats => p.effective_gpu_stats(),
                        Metric::CpuStats => p.effective_cpu_stats(),
                        _ => m.get(p),
                    });
                }
            }
            result
        })
    }
}
