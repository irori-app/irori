//! Restore the per-game generation section without touching other graphics settings.
use super::{FrameGenPanel, Method, active_frame_gen_method, hero::method_display_name};
use crate::graphics_mods::{confirm_panel_action, confirm_spec};
use gpui_kit::{
    Context, Div, ParentElement as _, Styled as _,
    assets::IconName,
    component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex},
    div,
};
use irori_settings_schema::GameSettingsOverrides;
use irori_ui::{backend, components::CapsuleBtn, i18n::t};

const GENERATION_KEYS: [&str; 4] = [
    "iroriLsfg",
    "iroriAfmf",
    "iroriSmoothMotion",
    "iroriSmoothMotionGraphicsQueue",
];

fn inherit(overrides: &mut GameSettingsOverrides) {
    for key in GENERATION_KEYS {
        overrides.reset(key);
    }
}

impl FrameGenPanel {
    pub(super) fn inheritance_row(&self, cx: &Context<Self>) -> Div {
        let settings = &backend(cx).settings;
        let app = settings.app();
        let defaults = &app.game;
        let default =
            active_frame_gen_method(&defaults.lsfg, &defaults.afmf, defaults.smooth_motion);
        let overrides = settings.overrides(&self.id);
        let changed = GENERATION_KEYS.iter().any(|k| overrides.is_overridden(k));
        let blocked = default != Method::Off && self.opti_generating(cx);
        let mut restore =
            CapsuleBtn::ghost("fg-inherit", t("settings.reshade.config.hotkey_reset"));
        restore.disabled = !changed || blocked;
        restore.debug_id = Some("fg-inherit".into());
        restore.tooltip = Some(t(if blocked {
            "settings.graphics.review_fg"
        } else {
            "settings.game.changed.reset_section_tip"
        }));
        restore.on_click = Some(Box::new(cx.listener(|_, _, w, cx| {
            let spec = confirm_spec(
                "fg-inherit",
                IconName::RotateCcw,
                t("settings.game.section.frame_gen"),
                t("settings.game.changed.reset_section_tip"),
                t("settings.reshade.config.hotkey_reset"),
                false,
            );
            confirm_panel_action(spec, w, cx, |this, _, cx| {
                let settings = &backend(cx).settings;
                let mut values = settings.overrides(&this.id);
                inherit(&mut values);
                settings.replace_overrides(&this.id, values);
                this.advanced_open = false;
                cx.notify();
            });
        })));
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .p_2()
            .gap_2()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.field.controller_profile.follow_global")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(method_display_name(default)),
                    ),
            )
            .child(restore)
    }
}

#[test]
fn graphics_review_generation_inherits_only_its_fields() {
    let mut overrides = GameSettingsOverrides::default();
    for key in GENERATION_KEYS {
        overrides.set(key, true.into());
    }
    for key in ["gamescope", "iroriFsr4Upgrade", "iroriReplay"] {
        overrides.set(key, true.into());
    }
    inherit(&mut overrides);
    assert!(
        GENERATION_KEYS
            .iter()
            .all(|key| !overrides.is_overridden(key))
    );
    assert_eq!(overrides.0.len(), 3);
}
