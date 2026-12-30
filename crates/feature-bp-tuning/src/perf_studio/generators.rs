//! Stage mutually exclusive frame generators without touching the profile until confirmed.
use crate::BpTuningView;
use crate::picker::PickerKind;
use gpui_kit::Context;
use irori_settings_schema::GameSettings;
use irori_ui::i18n::t;
use irori_ui_bigpicture::types::{
    FrameGenMethod, GeneratorSettings, GeneratorSwitch, active_frame_gen_method,
    apply_frame_gen_method,
};

fn resolve(game: &mut GameSettings, selecting_opti: bool, anr: bool) -> bool {
    let output = game.optiscaler.fg_output.trim();
    let opti = anr
        || game.optiscaler.force_mlfg_rdna3
        || !(output.is_empty()
            || output.eq_ignore_ascii_case("auto")
            || output.eq_ignore_ascii_case("nofg"));
    if !opti || active_frame_gen_method(&game.lsfg, &game.afmf) == FrameGenMethod::Off {
        return false;
    }
    if selecting_opti {
        apply_frame_gen_method(&mut game.lsfg, &mut game.afmf, FrameGenMethod::Off);
    } else {
        game.optiscaler.fg_output = "nofg".into();
        game.optiscaler.force_mlfg_rdna3 = false;
    }
    true
}

impl BpTuningView {
    pub(crate) fn choose_generator(
        &mut self,
        opti: bool,
        edit: impl Fn(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(st) = self.perf_studio.as_mut()
            && st.optiscaler_installed == Some(true)
            && st.optiscaler_enabled != Some(false)
            && let Some(id) = st.scope.game_id().cloned()
            && let Some(mut draft) = st.game_settings.clone()
        {
            let before = GeneratorSettings::read(&draft);
            edit(&mut draft);
            if resolve(&mut draft, opti, st.optiscaler_anr_fg) {
                if st.optiscaler_anr_fg && !opti {
                    st.status_msg = Some((t("bigpicture.perf.disable_anr"), true));
                    cx.notify();
                    return;
                }
                let change = GeneratorSwitch {
                    game: id,
                    before,
                    after: GeneratorSettings::read(&draft),
                    applied: false,
                };
                self.open_picker(PickerKind::GeneratorSwitch(Box::new(change)), cx);
                return;
            }
        }
        if opti {
            self.mutate_optiscaler_game(edit, cx);
        } else {
            self.mutate_game_perf(true, false, edit, cx);
        }
    }

    pub(crate) fn confirm_generator(
        &mut self,
        mut change: Box<GeneratorSwitch>,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        let valid = self.perf_studio.as_ref().is_some_and(|st| {
            st.scope.game_id() == Some(&change.game)
                && st
                    .game_settings
                    .as_ref()
                    .map(GeneratorSettings::read)
                    .as_ref()
                    == Some(if change.applied {
                        &change.after
                    } else {
                        &change.before
                    })
                && st.optiscaler_installed == Some(true)
                && st.optiscaler_enabled != Some(false)
                && (!st.optiscaler_anr_fg
                    || change.applied
                    || active_frame_gen_method(&change.after.lsfg, &change.after.afmf)
                        == FrameGenMethod::Off)
        });
        if ix != 1 || !valid {
            self.close_picker(cx);
            return;
        }
        let target = if change.applied {
            change.before.clone()
        } else {
            change.after.clone()
        };
        self.mutate_optiscaler_game(move |game| target.write(game), cx);
        if change.applied {
            self.close_picker(cx);
        } else {
            change.applied = true;
            self.open_picker(PickerKind::GeneratorSwitch(change), cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolve_both_directions_preserves_scale_and_restores_method() {
        for opti in [true, false] {
            let mut g = GameSettings::default();
            apply_frame_gen_method(&mut g.lsfg, &mut g.afmf, FrameGenMethod::Mako);
            g.lsfg.target_fps = 96;
            g.optiscaler.fg_output = "optifg".into();
            let before = g.clone();
            let rollback = GeneratorSettings::read(&g);
            assert!(resolve(&mut g, opti, false));
            assert_eq!(g.lsfg.enabled, !opti);
            assert_eq!(g.lsfg.target_fps, 96);
            assert_eq!(g.optiscaler.fg_output, if opti { "optifg" } else { "nofg" });
            rollback.write(&mut g);
            assert_eq!(g, before);
        }
    }
}
