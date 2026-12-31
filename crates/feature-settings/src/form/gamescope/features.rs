//! Shared cap, background limit, VRR, image, input and advanced options.
use super::{SettingsForm, editor::Editor, row};
use crate::displays::{hdr_badge, vrr_badge};
use crate::form::{frame_rate::vrr_fps_cap, render::divided_card, wave_card};
use crate::widgets::{ConfirmDialogSpec, disclosure_row, muted};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div,
};
use irori_services::displays::Display;
use irori_settings_schema::GamescopeSettings;
use irori_ui::i18n::{t, t_args};
use irori_ui_dialogs::gamescope_cards::{
    GsActionCb, GsValueCb, render_frame_gen_card, render_refresh_rate_row,
};
use std::rc::Rc;

pub(super) fn recommendation(gs: &GamescopeSettings, display: Option<&Display>) -> Option<u32> {
    if !gs.enable_adaptive_sync || !gs.is_enabled() {
        return None;
    }
    let mhz = display
        .filter(|d| d.enabled && d.vrr_capable != Some(false))?
        .current?
        .refresh_mhz?;
    let hz = mhz.saturating_add(500) / 1000;
    (hz >= 48).then(|| vrr_fps_cap(hz))
}

impl SettingsForm {
    fn gamescope_switch(
        &self,
        path: &'static str,
        id: &'static str,
        hint: Option<SharedString>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(spec) = crate::registry::find(path) else {
            return div().into_any_element();
        };
        let label = spec.label_text();
        let toggle = Switch::new(id)
            .checked(self.bool_value(path))
            .accessibility_label(label.clone())
            .on_click(cx.listener(move |this, on: &bool, w, cx| {
                this.write_gamescope(path, (*on).into(), w, cx)
            }));
        row(label, spec.help_text(), hint, toggle.into_any_element(), cx)
    }
    fn background_limit(&self, gs: &GamescopeSettings, cx: &Context<Self>) -> AnyElement {
        let idle = irori_runtime::frame_limit::parse_fps(&gs.fps_limiter_no_focus);
        let label = idle.map_or_else(
            || t("settings.gamescope.fps_uncapped"),
            |v| format!("{v} FPS").into(),
        );
        let choices = [0, 15, 30, 60].map(|n| {
            let name = if n == 0 {
                t("settings.gamescope.off")
            } else {
                format!("{n} FPS").into()
            };
            (name, Some(n), n == idle.unwrap_or_default())
        });
        let custom = (t("settings.frame_rate.custom_limit"), None, false);
        let menu = super::scaling::choice_menu(
            Button::new("gs-idle")
                .small()
                .outline()
                .icon(IconName::Moon)
                .label(label),
            choices.into_iter().chain([custom]),
            |this, choice, w, cx| match choice {
                Some(v) => Editor::Idle.save(this, &v.to_string(), "", w, cx),
                None => Editor::Idle.open(this, w, cx),
            },
            cx,
        );
        row(
            t("settings.gamescope.background"),
            t("settings.field.gamescope_fps_limiter_no_focus.tip"),
            Some(t("settings.gamescope.idle_hint")),
            menu,
            cx,
        )
    }
    fn advanced(&self, gs: &GamescopeSettings, cx: &Context<Self>) -> Div {
        let count = usize::from(gs.expose_wayland)
            + usize::from(gs.steam_integration)
            + usize::from(!gs.additional_options.trim().is_empty());
        let expanded = self.gamescope_advanced_expanded;
        let mut rows = vec![disclosure_row(
            "gs-advanced-disclosure",
            Some(IconName::Terminal),
            t("settings.page.advanced"),
            (count > 0).then(|| SharedString::from(count.to_string())),
            expanded,
            cx,
            cx.listener(move |this, _, _, cx| {
                this.gamescope_advanced_expanded = !expanded;
                cx.notify();
            }),
        )];
        if expanded {
            if self.gamescope_draft.is_none()
                && let Some(link) = self.studio_link(
                    "gs-open-hud",
                    "panel.performance-hud",
                    t("settings.page.performance_hud"),
                    cx,
                )
            {
                rows.push(h_flex().px_4().py_2().child(link).into_any_element());
            }
            rows.push(self.gamescope_switch(
                "gamescope.exposeWayland",
                "gs-wayland-switch",
                None,
                cx,
            ));
            rows.push(self.gamescope_switch(
                "gamescope.steamIntegration",
                "gs-steam-switch",
                None,
                cx,
            ));
            rows.push(row(
                Editor::Args.title(),
                t("settings.field.gamescope_additional_options.tip"),
                None,
                Button::new("gs-args")
                    .small()
                    .outline()
                    .label(t("settings.common.edit"))
                    .on_click(cx.listener(|this, _, w, cx| Editor::Args.open(this, w, cx)))
                    .into_any_element(),
                cx,
            ));
            if !gs.additional_options.is_empty() {
                rows.push(
                    muted(gs.additional_options.clone(), cx)
                        .px_4()
                        .py_2()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .into_any_element(),
                );
            }
        }
        divided_card(rows, cx).rounded_xl()
    }
    pub(super) fn render_gamescope_features_column(
        &self,
        gs: &GamescopeSettings,
        display: Option<&Display>,
        cap: Option<u32>,
        has_reset: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let hint = |badge: Option<(SharedString, crate::displays::CapabilityTone)>| {
            badge.map(|(label, _)| {
                if let Some(d) = display
                    && !d.connector.is_empty()
                {
                    format!("{label} · {}", d.connector).into()
                } else {
                    label
                }
            })
        };
        let active = cap.map_or_else(
            || t("settings.gamescope.fps_uncapped"),
            |v| format!("{v} FPS").into(),
        );
        let view = cx.entity().downgrade();
        let (v_ref, v_ref_custom, v_fg, v_fg_q) = (view.clone(), view.clone(), view.clone(), view);
        let on_refresh: GsValueCb<Option<u32>> = Rc::new(move |hz, w, cx| {
            let s = hz.map(|n| n.to_string()).unwrap_or_default();
            if let Some(form) = v_ref.upgrade() {
                form.update(cx, |this, cx| {
                    this.write_gamescope("gamescope.iroriRefreshRate", s.into(), w, cx)
                });
            }
        });
        let on_refresh_custom: GsActionCb = Rc::new(move |w, cx| {
            if let Some(form) = v_ref_custom.upgrade() {
                form.update(cx, |this, cx| Editor::Refresh.open(this, w, cx));
            }
        });
        let refresh_row =
            render_refresh_rate_row(gs.parsed_refresh_rate(), on_refresh, on_refresh_custom, cx);
        let mut rows = vec![
            row(
                t("settings.gamescope.active_fps_label"),
                t("settings.gamescope.active_fps_tip"),
                Some(t("settings.gamescope.shared_limit")),
                Button::new("gs-cap")
                    .small()
                    .outline()
                    .label(active.clone())
                    .icon(IconName::ChevronRight)
                    .on_click(cx.listener(move |this, _, w, cx| Editor::Cap(cap).open(this, w, cx)))
                    .into_any_element(),
                cx,
            ),
            refresh_row,
            self.background_limit(gs, cx),
            self.gamescope_switch(
                "gamescope.enableAdaptiveSync",
                "gs-vrr-switch",
                hint(display.and_then(vrr_badge)),
                cx,
            ),
        ];
        if let Some(target) = recommendation(gs, display).filter(|&n| cap != Some(n)) {
            let title = t_args(
                "settings.gamescope.match_vrr",
                &[("fps", &target.to_string())],
            );
            rows.push(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .px_4()
                    .py_2()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(muted(t("settings.gamescope.group_pacing"), cx).text_xs())
                    .child(
                        Button::new("gs-match-vrr")
                            .ghost()
                            .small()
                            .icon(IconName::Gauge)
                            .label(title.clone())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.confirm_gamescope(
                                    ConfirmDialogSpec {
                                        id_prefix: "gs-vrr-confirm",
                                        icon: IconName::Gauge,
                                        title: title.clone(),
                                        description: t_args(
                                            "settings.gamescope.replace_limit",
                                            &[("current", &active), ("fps", &target.to_string())],
                                        ),
                                        confirm_label: title.clone(),
                                        danger: false,
                                    },
                                    move |this, w, cx| this.apply_fps_cap(Some(target), w, cx),
                                    w,
                                    cx,
                                )
                            })),
                    )
                    .into_any_element(),
            );
        }
        let pacing = wave_card::card(
            t("settings.group.frame_rate"),
            IconName::Activity,
            true,
            rows,
            cx,
        );
        let image = wave_card::card(
            t("settings.gamescope.group_features"),
            IconName::Sun,
            true,
            vec![
                self.gamescope_switch(
                    "gamescope.enableHdr",
                    "gs-hdr-switch",
                    hint(display.and_then(hdr_badge)),
                    cx,
                ),
                self.gamescope_switch(
                    "gamescope.enableForceGrabCursor",
                    "gs-grab-switch",
                    gs.enable_force_grab_cursor
                        .then(|| t("settings.gamescope.pill_cursor")),
                    cx,
                ),
            ],
            cx,
        );
        let frame_gen = render_frame_gen_card(
            gs,
            self.gamescope_probe.as_ref().is_some_and(|p| p.is_anatase),
            Rc::new(move |on, w, cx| {
                if let Some(form) = v_fg.upgrade() {
                    form.update(cx, |this, cx| {
                        this.write_gamescope("gamescope.iroriFrameGen", on.into(), w, cx)
                    });
                }
            }),
            Rc::new(move |q, w, cx| {
                if let Some(form) = v_fg_q.upgrade() {
                    form.update(cx, |this, cx| {
                        this.write_gamescope("gamescope.iroriFrameGenQuality", q.into(), w, cx)
                    });
                }
            }),
            window,
            cx,
        );
        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .child(pacing)
            .child(frame_gen)
            .child(image)
            .child(self.advanced(gs, cx))
            .when(has_reset, |d| {
                d.child(
                    h_flex().justify_end().child(
                        Button::new("gs-reset-group")
                            .small()
                            .ghost()
                            .icon(IconName::RotateCcw)
                            .label(t("settings.gamescope.reset"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.confirm_gamescope(
                                    ConfirmDialogSpec {
                                        id_prefix: "gs-reset-confirm",
                                        icon: IconName::RotateCcw,
                                        title: t("settings.gamescope.reset"),
                                        description: t("settings.gamescope.reset_note"),
                                        confirm_label: t("settings.game.reset_all.confirm"),
                                        danger: true,
                                    },
                                    Self::reset_gamescope_group,
                                    w,
                                    cx,
                                )
                            })),
                    ),
                )
            })
    }
}
