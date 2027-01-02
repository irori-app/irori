//! Launch settings for defaults and individual games. Use the same registry
//! filters for each runner and keep a single instance of every panel.

#[cfg(test)]
mod tests;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_ui::components::divided_stack;
use irori_ui::i18n::t;

use super::{SettingsForm, control_helpers::viewport_rem, wave_card::card};
use crate::registry::FieldSpec;
use crate::widgets::{disclosure_row, group_panel};

pub(super) const SESSION: &str = "launch-session";
pub(super) const INTEGRATIONS: &str = "launch-integrations";
pub(super) const SANDBOX: &str = "launch-sandbox";
const STEAM: &str = "launch-steam";
const COMMAND: &str = "launch-command";
const ENVIRONMENT: &str = "launch-environment";
const PROGRAMS: &str = "launch-programs";

pub(super) fn area(spec: &FieldSpec) -> &'static str {
    match spec.path {
        "panel.steamLaunchOptions" => STEAM,
        "panel.launchPresets" | "panel.howItStarts" => spec.path,
        "iroriSessionTrackMode"
        | "iroriSessionTrackProcess"
        | "iroriSessionTrackFolder"
        | "iroriControllerProfile"
        | "iroriScControllerProfile"
        | "iroriVirtualXboxPad" => SESSION,
        "wrapperOptions" | "enviromentOptions" | "steamRuntime" | "iroriRosetta" => ENVIRONMENT,
        "panel.launchPrograms" | "panel.actions" => PROGRAMS,
        "iroriDiscordPresence"
        | "iroriInSunshine"
        | "iroriSteamOverlay"
        | "iroriSteamAppId"
        | "offlineMode"
        | "ignoreGameUpdates"
        | "verboseLogs" => INTEGRATIONS,
        _ if spec.group == "settings.group.sandbox" => SANDBOX,
        _ if spec.group == "settings.group.scripts" => PROGRAMS,
        _ => COMMAND,
    }
}

fn order(path: &str) -> u8 {
    match path {
        "panel.launchPrograms" | "wrapperOptions" => 0,
        "launcherArgs" | "enviromentOptions" => 1,
        "language" => 2,
        "panel.actions" => 4,
        _ => 3,
    }
}

impl SettingsForm {
    pub(super) fn reveal_launch(&mut self, spec: &FieldSpec) {
        if matches!(area(spec), SESSION | INTEGRATIONS | SANDBOX | STEAM) {
            self.pref_open.insert(area(spec));
        }
    }

    fn launch_panel(&self, path: &'static str, padded: bool) -> Option<AnyElement> {
        self.panels.get(path).map(|view| {
            div()
                .id(ElementId::Name(format!("row-{path}").into()))
                .debug_selector(move || format!("row-{path}"))
                .w_full()
                .min_w_0()
                .when(padded, |d| d.px_4().py_3())
                .child(view.clone())
                .into_any_element()
        })
    }

    pub(super) fn launch_disclosure(
        &self,
        id: &'static str,
        title: SharedString,
        icon: IconName,
        badge: Option<SharedString>,
        rows: Vec<AnyElement>,
        cx: &Context<Self>,
    ) -> Div {
        let open = self.pref_open.contains(id);
        group_panel(cx)
            .min_w_0()
            .child(
                div()
                    .id(ElementId::Name(format!("{id}-header").into()))
                    .debug_selector(move || id.into())
                    .child(disclosure_row(
                        id,
                        Some(icon),
                        title,
                        badge,
                        open,
                        cx,
                        cx.listener(move |this, _, _, cx| {
                            if !this.pref_open.remove(id) {
                                this.pref_open.insert(id);
                            }
                            cx.notify();
                        }),
                    )),
            )
            .when(open, |d| d.child(divided_stack(rows, cx)))
    }

    fn launch_card(
        &self,
        id: &'static str,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let mut group: Vec<_> = fields.iter().copied().filter(|f| area(f) == id).collect();
        group.sort_by_key(|f| order(f.path));
        let rows: Vec<_> = group
            .into_iter()
            .filter_map(|spec| match spec.path {
                "panel.steamLaunchOptions" => self.launch_panel(spec.path, true),
                "panel.launchPrograms" | "panel.actions" => self.launch_panel(spec.path, false),
                "wrapperOptions" | "enviromentOptions" => {
                    Some(self.render_launch_pair_section(spec, cx))
                }
                "iroriScControllerProfile"
                    if !self.sc_controller.available
                        && self
                            .effective
                            .sc_controller_profile
                            .as_deref()
                            .is_none_or(|p| p.trim().is_empty()) =>
                {
                    None
                }
                "iroriVirtualXboxPad" if !cfg!(target_os = "linux") => None,
                "iroriBeforeLaunchScriptAlongside"
                    if !self.bool_value(spec.path)
                        && self
                            .value("beforeLaunchScriptPath")
                            .and_then(|v| v.as_str())
                            .is_none_or(|s| s.trim().is_empty())
                        && self.highlighted_field != Some(spec.path)
                        && !self.is_overridden(spec) =>
                {
                    None
                }
                _ => Some(self.render_field(spec, true, window, cx)),
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        let (label, icon) = match id {
            ENVIRONMENT => (
                "settings.group.wrappers_and_environment",
                IconName::FileBraces,
            ),
            PROGRAMS
                if !fields
                    .iter()
                    .any(|f| matches!(f.path, "panel.launchPrograms" | "panel.actions")) =>
            {
                ("settings.launch.scripts_label", IconName::Folder)
            }
            PROGRAMS => ("settings.launch.companions_scripts", IconName::Folder),
            STEAM => {
                return Some(self.launch_disclosure(
                    STEAM,
                    t("settings.field.panel_steam_launch.label"),
                    IconName::Terminal,
                    Some(t("settings.section.advanced")),
                    rows,
                    cx,
                ));
            }
            SESSION => {
                let mode = self.value("iroriSessionTrackMode").and_then(|v| v.as_str());
                let badge = fields
                    .iter()
                    .any(|f| f.path == "iroriSessionTrackMode")
                    .then(|| {
                        t(match mode {
                            Some("process") => "settings.option.session_track.process",
                            Some("folder") => "settings.option.session_track.folder",
                            _ => "settings.option.session_track.auto",
                        })
                    });
                return Some(self.launch_disclosure(
                    SESSION,
                    t("settings.launch.session"),
                    IconName::Gamepad2,
                    badge,
                    rows,
                    cx,
                ));
            }
            _ => ("settings.group.command", IconName::Rocket),
        };
        Some(card(t(label), icon, true, rows, cx))
    }

    pub(super) fn render_launch_layout(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let panel = |path: &'static str, padded| {
            fields
                .iter()
                .find(|f| f.path == path)
                .and_then(|_| self.launch_panel(path, padded))
                .map(|p| group_panel(cx).child(p))
        };
        let presets = panel("panel.launchPresets", false);
        let preview = panel("panel.howItStarts", true);
        let command = self.launch_card(COMMAND, fields, window, cx);
        let session = self.launch_card(SESSION, fields, window, cx);
        let environment = self.launch_card(ENVIRONMENT, fields, window, cx);
        let programs = self.launch_card(PROGRAMS, fields, window, cx);
        let integrations = self.render_launch_integrations_card(fields, window, cx);
        let sandbox = self.render_launch_sandbox_card(fields, window, cx);
        let steam = self.launch_card(STEAM, fields, window, cx);
        let left = [command, preview, session, steam];
        let right = [environment, programs, integrations, sandbox];
        let wide = viewport_rem(window) >= 76.
            && left.iter().any(Option::is_some)
            && right.iter().any(Option::is_some);
        let column = || v_flex().flex_1().min_w_0().gap_4();
        let mut root = v_flex()
            .w_full()
            .max_w(rems(84.))
            .gap_4()
            .when(!first_tight && presets.is_none(), |d| d.pt_4())
            .children(presets);
        root = if wide {
            root.child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_start()
                    .child(column().children(left.into_iter().flatten()))
                    .child(column().children(right.into_iter().flatten())),
            )
        } else {
            root.children(left.into_iter().chain(right).flatten())
        };
        Some(root)
    }
}
