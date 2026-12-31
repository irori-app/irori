//! Display, scaling, pacing and input settings shared by the game and defaults forms.
mod draft;
pub(super) use draft::Draft;
mod editor;
mod features;
mod preview;
mod scaling;
#[cfg(test)]
mod tests;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use irori_core_io::session_config as sess;
use irori_services::displays::Display;
use irori_settings_schema::{AppSettings, GamescopeSettings};
use irori_ui::backend;
use irori_ui::components::{PillTone, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
pub(super) use irori_ui_dialogs::gamescope_cards::{
    GamescopeStatus, aspect_tag, gamescope_status, gs_row as row,
};
use irori_ui_dialogs::gamescope_cards::{
    HandheldSessionAction, HandheldSessionProps, render_handheld_session_card,
};
use serde_json::Value;
use std::rc::Rc;

use super::render::viewport_rem;
use super::{FormTarget, SettingsForm};
use crate::widgets::{ConfirmDialogSpec, muted, open_confirm_dialog, semantic_pill_tag};

pub(super) fn parse_dim(s: &str) -> Option<u32> {
    let v = s.trim().parse::<u32>().ok()?;
    (v > 0).then_some(v)
}

pub(super) fn upscale_short_label(method: &str) -> &'static str {
    match method {
        "nis" => "NIS",
        "sgsr" => "SGSR",
        "integer" => "Integer",
        "stretch" => "Stretch",
        _ => "FSR",
    }
}

impl SettingsForm {
    pub(super) fn string_value(&self, path: &str) -> String {
        self.value(path)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    pub(super) fn target_display<'a>(&'a self, prefer_output: &str) -> Option<&'a Display> {
        let report = self.displays.as_deref()?;
        if !prefer_output.is_empty()
            && let Some(found) = report
                .displays
                .iter()
                .find(|d| d.connector.eq_ignore_ascii_case(prefer_output))
        {
            return Some(found);
        }
        report
            .displays
            .iter()
            .find(|d| d.primary && d.enabled)
            .or_else(|| report.displays.iter().find(|d| d.enabled))
            .or_else(|| report.displays.first())
    }

    fn reset_gamescope_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.target {
            FormTarget::Game(id) => {
                if let Some(draft) = &mut self.gamescope_draft {
                    draft.reset_group();
                } else {
                    backend(cx).settings.set_game_value(id, "gamescope", None);
                }
            }
            FormTarget::App | FormTarget::Defaults => backend(cx).settings.update_app(|s| {
                s.game.gamescope = GamescopeSettings::default();
            }),
        }
        self.errors
            .retain(|path, _| !path.starts_with("gamescope."));
        self.reload(window, cx);
    }

    /// Old installations infer the master switch from the selected features.
    /// Pin the current state only when the edit would flip that implicit switch.
    fn write_gamescope(
        &mut self,
        path: &'static str,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .value("gamescope.iroriEnabled")
            .is_none_or(Value::is_null)
            && let Some(old) = self.value("gamescope")
            && let Some(leaf) = path.strip_prefix("gamescope.")
            && let Ok(old) = serde_json::from_value::<GamescopeSettings>(old.clone())
            && let Ok(new) = crate::value::with_path(&old, leaf, value.clone())
            && old.is_enabled() != new.is_enabled()
        {
            self.write(
                "gamescope.iroriEnabled",
                Value::Bool(old.is_enabled()),
                window,
                cx,
            );
        }
        self.write(path, value, window, cx);
    }

    fn confirm_gamescope(
        &self,
        spec: ConfirmDialogSpec,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = cx.entity().downgrade();
        open_confirm_dialog(
            spec,
            move |window, cx| {
                if let Some(form) = form.upgrade() {
                    form.update(cx, |this, cx| action(this, window, cx));
                }
            },
            window,
            cx,
        );
    }

    fn master(&self, enabled: bool, changed: bool, dependent: bool, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        let subtitle = t("settings.game.section.display_perf");
        let probed = self
            .gamescope_probe
            .as_ref()
            .map(|p| p.installed.then(|| p.version.clone().unwrap_or_default()));
        let status = gamescope_status(probed.as_ref(), irori_core_io::host::is_flatpak());
        use GamescopeStatus as S;
        let is_anatase = self.gamescope_probe.as_ref().is_some_and(|p| p.is_anatase);
        let (unavailable, state) = match &status {
            S::Version(v) if is_anatase => (false, format!("Gamescope {v} (Anatase)").into()),
            S::Version(v) => (false, format!("Gamescope {v}").into()),
            S::InstalledUnknownVersion if is_anatase => (false, "Gamescope (Anatase)".into()),
            S::InstalledUnknownVersion => (false, t("settings.gamescope.unknown_version")),
            S::MissingInFlatpak => (true, t("settings.gamescope.flatpak_unavailable")),
            S::NotInstalled => (true, t("settings.gamescope.not_installed")),
            S::Pending => (false, t("settings.common.loading")),
        };
        let version = format!("{subtitle} · {state}");
        let toggle = Switch::new("gs-enabled-switch")
            .checked(enabled)
            .accessibility_label(t("settings.field.gamescope_enabled.label"))
            .tooltip(t("settings.field.gamescope_enabled.tip"))
            .on_click(cx.listener(move |this, on: &bool, window, cx| {
                if !on && dependent {
                    this.confirm_gamescope(
                        ConfirmDialogSpec {
                            id_prefix: "gs-confirm-off",
                            icon: IconName::MonitorOff,
                            title: t("settings.gamescope.disable"),
                            description: t("settings.gamescope.limiter_warning"),
                            confirm_label: t("settings.gamescope.disable"),
                            danger: false,
                        },
                        |this, w, cx| this.write("gamescope.iroriEnabled", false.into(), w, cx),
                        window,
                        cx,
                    );
                } else {
                    this.write("gamescope.iroriEnabled", Value::Bool(*on), window, cx);
                }
            }));
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_2()
            .debug_selector(|| "gamescope-master-card".into())
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(9.))
                    .gap_0p5()
                    .child(
                        div()
                            .text_2xl()
                            .font_semibold()
                            .child(t("settings.group.gamescope")),
                    )
                    .child(
                        muted(version, cx)
                            .text_sm()
                            .when(unavailable, |d| d.text_color(c.warn_fg)),
                    )
                    .when(status == GamescopeStatus::MissingInFlatpak, |col| {
                        col.child(muted(t("settings.gamescope.flatpak_note"), cx).text_xs())
                    }),
            )
            .when(
                changed && matches!(self.target, FormTarget::Game(_)) && !self.highlight_changed,
                |row| {
                    row.child(semantic_pill_tag(
                        t("settings.field.overridden"),
                        c.info,
                        cx,
                    ))
                },
            )
            .child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .items_center()
                    .rounded_lg()
                    .border_1()
                    .border_color(c.hairline)
                    .bg(c.secondary.opacity(0.45))
                    .text_sm()
                    .child(if enabled {
                        t("settings.common.on")
                    } else {
                        t("settings.gamescope.off")
                    })
                    .child(toggle),
            )
    }

    pub(super) fn render_gamescope_studio(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let app = backend(cx).settings.app();
        let game = match self.target {
            FormTarget::Game(_) => &self.effective,
            _ => &app.game,
        };
        let gs = &game.gamescope;
        let enabled = gs.is_enabled();
        let has_reset = match self.target {
            FormTarget::Game(_) => self.overridden.contains("gamescope"),
            _ => gs != &GamescopeSettings::default(),
        };
        let display = self.target_display(&gs.prefer_output);
        let preview = preview::Preview::new(gs, display);
        let steam = matches!(&self.target, FormTarget::Game(id) if id.runner == irori_core::Runner::Steam && !self.steam_aurelia_launch);
        let (command, limit) = irori_runtime::wrappers::gamescope_preview(
            &app,
            game,
            self.native,
            steam,
            self.gamescope_probe.as_ref(),
        );
        let dependent = limit
            .is_some_and(|l| l.limiter == irori_runtime::frame_limit::Limiter::Gamescope)
            && (self.string_value("iroriFpsLimiter") == "gamescope" || !game.enable_dxvk_fps_limit);
        let active_cap = limit.map(|l| l.fps);
        let width = viewport_rem(window);
        let mut root = v_flex()
            .w_full()
            .min_w_0()
            .max_w(rems(72.))
            .gap_4()
            .when(self.gamescope_draft.is_some(), |d| {
                d.child(self.draft_actions(cx))
            })
            .child(self.master(enabled, has_reset, dependent, cx));
        let warning = |id: &'static str, icon, message, action: Option<Button>| {
            status_banner(
                id.into(),
                icon,
                PillTone::Warning,
                message,
                action.map(|b| b.into_any_element()),
                cx,
            )
        };
        let action =
            |id: &'static str, label: SharedString| Button::new(id).small().outline().label(label);
        if irori_runtime::locations::is_gamescope_session() {
            root = root.child(warning(
                "gs-session",
                IconName::Info,
                t("settings.gamescope.running_session"),
                None,
            ));
        } else if self
            .gamescope_probe
            .as_ref()
            .is_some_and(|p| p.custom_path_missing)
        {
            root = root.child(warning(
                "gs-custom-missing",
                IconName::MonitorOff,
                t("settings.gamescope.session.bin_missing"),
                None,
            ));
        } else if self.gamescope_probe.as_ref().is_some_and(|p| !p.installed) {
            let message = if irori_runtime::locations::is_flatpak() {
                t("settings.gamescope.missing_flatpak")
            } else {
                t("settings.gamescope.missing")
            };
            let refresh = action("gs-recheck", t("settings.common.refresh")).on_click(cx.listener(
                |this, _, w, cx| {
                    this.gamescope_probe = None;
                    this.load_displays(w, cx);
                    cx.notify();
                },
            ));
            root = root.child(warning(
                "gs-missing",
                IconName::MonitorOff,
                message,
                Some(refresh),
            ));
        }
        if !enabled {
            let activate =
                action("gs-turn-on", t("settings.gamescope.activate")).on_click(cx.listener(
                    |this, _, w, cx| this.write("gamescope.iroriEnabled", true.into(), w, cx),
                ));
            root = root.child(warning(
                "gs-off",
                IconName::MonitorOff,
                t("settings.gamescope.dormant"),
                Some(activate),
            ));
            if dependent {
                let fix = action("gs-fix-cap", t("settings.frame_rate.limiter_short")).on_click(
                    cx.listener(move |this, _, w, cx| {
                        editor::Editor::Cap(active_cap).open(this, w, cx)
                    }),
                );
                root = root.child(warning(
                    "gs-cap-off",
                    IconName::Gauge,
                    t("settings.frame_rate.needs_gamescope"),
                    Some(fix),
                ));
            }
        }
        if enabled && game.enable_wine_wayland {
            root = root.child(warning(
                "gs-wine-wayland",
                IconName::Info,
                t("settings.gamescope.wine_wayland_note"),
                None,
            ));
        }
        root = root.children(self.output_warnings(cx));
        if enabled
            && let Some(display) = display
            && let Some(alt) = self.compatible_display(gs, display)
        {
            let connector = alt.connector.clone();
            let text = t_args(
                "settings.gamescope.match_display",
                &[("display", &alt.label())],
            );
            let switch =
                action("gs-match-compatible", text).on_click(cx.listener(move |this, _, w, cx| {
                    this.write_gamescope("gamescope.preferOutput", connector.clone().into(), w, cx)
                }));
            root = root.child(h_flex().justify_end().child(switch));
        }
        if let Some((out_width, height)) = preview.adjusted_output(gs.enable_upscaling) {
            let size = format!("{out_width} × {height}");
            let text = t_args("settings.gamescope.adjust_output", &[("size", &size)]);
            let fix = action("gs-ratio", text).on_click(cx.listener(move |this, _, w, cx| {
                this.save_resolution(true, &out_width.to_string(), &height.to_string(), w, cx)
            }));
            root = root.child(warning(
                "gs-ratio-warning",
                IconName::Scaling,
                t("settings.gamescope.ratio_warning"),
                Some(fix),
            ));
        }
        root = root.child(
            self.pipeline(gs, preview, display, command, width, cx)
                .when(self.highlight_changed && has_reset, |panel| {
                    panel.border_color(UiColors::of(cx).warning)
                }),
        );
        let left = self.render_gamescope_scaling_column(gs, display, window, cx);
        let right =
            self.render_gamescope_features_column(gs, display, active_cap, has_reset, window, cx);
        let body = if width >= 58. {
            root.child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .when(width >= 74., |d| d.flex_basis(rems(4.)))
                            .child(left),
                    )
                    .child(v_flex().flex_1().min_w_0().child(right)),
            )
        } else {
            root.child(left).child(right)
        };
        if cfg!(target_os = "linux") && matches!(self.target, FormTarget::Defaults) {
            body.child(self.handheld_session_card(&app, cx))
        } else {
            body
        }
    }

    fn apply_handheld_action(
        &mut self,
        action: HandheldSessionAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            HandheldSessionAction::SetBin(path) => {
                backend(cx)
                    .settings
                    .update_app(|s| s.gamescope_path = path.clone());
                let write_path = path.clone();
                self.write_session_cfg(
                    w,
                    cx,
                    move || {
                        sess::write_gamescope_bin(
                            (!write_path.is_empty()).then_some(write_path.as_str()),
                        )
                    },
                    |c, p| c.gamescope_bin = p,
                    path,
                    true,
                );
            }
            HandheldSessionAction::SetCompositor(comp) => self.write_session_cfg(
                w,
                cx,
                move || sess::write_session_compositor(comp),
                |c, v| c.compositor = v.into(),
                comp,
                false,
            ),
            HandheldSessionAction::SetOverlayE(on) => self.write_session_cfg(
                w,
                cx,
                move || sess::write_gamescope_integration(on),
                |c, v| c.gamescope_integration = v,
                on,
                false,
            ),
            HandheldSessionAction::SetSessionHdr(on) => self.write_session_cfg(
                w,
                cx,
                move || sess::write_gamescope_hdr(on),
                |c, v| c.gamescope_hdr = v,
                on,
                false,
            ),
            HandheldSessionAction::SetSessionVrr(on) => self.write_session_cfg(
                w,
                cx,
                move || sess::write_gamescope_vrr(on),
                |c, v| c.gamescope_vrr = v,
                on,
                false,
            ),
            HandheldSessionAction::SetSessionRefresh(hz) => self.write_session_cfg(
                w,
                cx,
                move || sess::write_gamescope_refresh(hz),
                |c, v| c.gamescope_refresh = v,
                hz,
                false,
            ),
        }
    }

    fn write_session_cfg<T: Clone + Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        io: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
        apply: impl FnOnce(&mut sess::SessionConfig, T) + 'static,
        val: T,
        reprobe: bool,
    ) {
        apply(
            self.session_config.get_or_insert_with(Default::default),
            val,
        );
        let job = backend(cx).spawn_blocking(io);
        let task = irori_ui::run(cx, async move { job.await? });
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = task.await {
                tracing::warn!("session.conf update failed: {e:#}");
            }
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                if reprobe {
                    this.gamescope_probe = None;
                    this.load_displays(w, cx);
                }
                cx.notify();
            }) {
                tracing::debug!(?e, "settings form dropped before session.conf refresh");
            }
        })
        .detach();
        cx.notify();
    }

    fn handheld_session_card(&self, app: &AppSettings, cx: &Context<Self>) -> Div {
        let view = cx.entity().downgrade();
        render_handheld_session_card(
            HandheldSessionProps {
                gamescope_path: app.gamescope_path.clone(),
                custom_path_missing: self
                    .gamescope_probe
                    .as_ref()
                    .is_some_and(|p| p.custom_path_missing),
                session_config: self.session_config.clone().unwrap_or_default(),
                on_action: Rc::new(move |action, w, cx| {
                    if let Some(form) = view.upgrade() {
                        form.update(cx, |this, cx| this.apply_handheld_action(action, w, cx));
                    }
                }),
            },
            cx,
        )
    }

    fn compatible_display(&self, gs: &GamescopeSettings, current: &Display) -> Option<&Display> {
        if !(gs.enable_hdr && current.hdr_capable == Some(false)
            || gs.enable_adaptive_sync && current.vrr_capable == Some(false))
        {
            return None;
        }
        self.displays.as_deref()?.displays.iter().find(|d| {
            d.enabled
                && !d.connector.is_empty()
                && (!gs.enable_hdr || d.hdr_capable == Some(true))
                && (!gs.enable_adaptive_sync || d.vrr_capable == Some(true))
        })
    }
}
