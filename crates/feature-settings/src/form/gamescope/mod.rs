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
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::displays::Display;
use irori_settings_schema::GamescopeSettings;
use irori_ui::backend;
use irori_ui::components::{PillTone, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use serde_json::Value;

use super::render::viewport_rem;
use super::{FormTarget, SettingsForm};
use crate::widgets::{ConfirmDialogSpec, muted, open_confirm_dialog, semantic_pill_tag};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GamescopeStatus {
    Pending,
    Version(String),
    InstalledUnknownVersion,
    MissingInFlatpak,
    NotInstalled,
}

pub(super) fn gamescope_status(probed: Option<&Option<String>>, flatpak: bool) -> GamescopeStatus {
    use GamescopeStatus as S;
    match probed {
        None => S::Pending,
        Some(Some(ver)) if ver.trim().is_empty() => S::InstalledUnknownVersion,
        Some(Some(ver)) => S::Version(ver.clone()),
        Some(None) if flatpak => S::MissingInFlatpak,
        Some(None) => S::NotInstalled,
    }
}

pub(super) fn aspect_tag(w: u32, h: u32) -> SharedString {
    if w == 0 || h == 0 {
        return t("settings.gamescope.auto_short");
    }
    let r = w as f32 / h as f32;
    for (target, tol, label) in [
        (21.0 / 9.0, 0.14, "21:9"),
        (32.0 / 9.0, 0.22, "32:9"),
        (16.0 / 9.0, 0.08, "16:9"),
        (16.0 / 10.0, 0.08, "16:10"),
        (4.0 / 3.0, 0.08, "4:3"),
    ] {
        if (r - target).abs() < tol {
            return label.into();
        }
    }
    format!("{r:.1}:1").into()
}

pub(super) fn parse_dim(s: &str) -> Option<u32> {
    let v = s.trim().parse::<u32>().ok()?;
    (v > 0).then_some(v)
}

pub(super) fn upscale_short_label(method: &str) -> &'static str {
    match method {
        "nis" => "NIS",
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
        let (unavailable, state) = match &status {
            S::Version(v) => (false, format!("Gamescope {v}").into()),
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
        let right = self.render_gamescope_features_column(gs, display, active_cap, has_reset, cx);
        if width >= 58. {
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
        }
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

fn row(
    label: SharedString,
    tip: SharedString,
    hint: Option<SharedString>,
    control: AnyElement,
    cx: &App,
) -> AnyElement {
    let id = gpui_kit::ElementId::Name(format!("gs-tip-{label}").into());
    h_flex()
        .w_full()
        .gap_2()
        .px_4()
        .py_3()
        .min_h(rems(3.6))
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(
            v_flex()
                .id(id)
                .flex_1()
                .min_w(rems(6.))
                .gap_0p5()
                .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                .child(div().text_sm().font_semibold().child(label))
                .when_some(hint, |d, hint| d.child(muted(hint, cx).text_xs())),
        )
        .child(control)
        .into_any_element()
}
