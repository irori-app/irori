//! Session-tracking selector (`Auto` | `Process` | `Folder`) inside the
//! `Launch and details` card of [`SideloadDialog`], for Flatpak or native apps
//! that open an intermediate launcher (such as Prism Launcher starting Minecraft).

use std::path::PathBuf;

use gpui_kit::component::input::Input;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_core::GameId;
use irori_services::Backend;
use irori_settings_schema::{GameSettings, SessionTrackMode};
use irori_ui::i18n::t;
use irori_ui::store_ports::sideload::{SessionTrack, SideloadApp};
use irori_ui::theme::UiColors;

use crate::dialogs::{muted_xs, optional_text, text, track_pill};

use super::SideloadDialog;
use super::helpers::path_str;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum TrackMode {
    #[default]
    Auto,
    Process,
    Folder,
}

pub(super) struct EditLaunchSettings {
    pub(super) env: String,
    pub(super) had_env: bool,
    pub(super) sandbox: irori_settings_schema::SandboxSettings,
    pub(super) had_sandbox: bool,
    pub(super) user_ov: Option<irori_core::GameOverrides>,
    pub(super) track_mode: TrackMode,
    pub(super) track_process: String,
    pub(super) track_folder: String,
    pub(super) working_dir: String,
}

/// Hydrate per-game env, sandbox, artwork overrides, session-tracking, and
/// working directory for [`SideloadDialog::with_app`].
pub(super) fn load_edit_settings(
    b: &Backend,
    editing: Option<&str>,
    legacy_track: &SessionTrack,
    sandbox_default: irori_settings_schema::SandboxSettings,
) -> EditLaunchSettings {
    let (env, had_env, sandbox, had_sandbox, user_ov, eff) = match editing {
        Some(name) => {
            let id = GameId::new(irori_core::Runner::Sideload, name);
            let (ov, eff) = (b.settings.overrides(&id), b.settings.game(&id));
            let had_env = ov.is_overridden("enviromentOptions");
            let env = if had_env {
                super::helpers::format_env_vars(&eff.environment_options)
            } else {
                String::new()
            };
            let had_sb = ov.is_overridden("iroriSandbox");
            let sb = super::sandbox::initial_sideload_sandbox(had_sb, eff.sandbox, sandbox_default);
            (
                env,
                had_env,
                sb,
                had_sb,
                super::helpers::game_overrides(b, &id),
                Some(eff),
            )
        }
        None => (String::new(), false, sandbox_default, false, None, None),
    };
    let (track_mode, track_process, track_folder, working_dir) =
        initial_track_and_cwd(legacy_track, eff.as_ref());
    EditLaunchSettings {
        env,
        had_env,
        sandbox,
        had_sandbox,
        user_ov,
        track_mode,
        track_process,
        track_folder,
        working_dir,
    }
}

pub(super) fn should_expand_more(
    is_editing: bool,
    existing: &SideloadApp,
    initial_env: &str,
    has_extra_launch: bool,
) -> bool {
    is_editing
        && (!existing.launcher_args.is_empty()
            || !initial_env.is_empty()
            || has_extra_launch
            || existing.command.is_some()
            || !existing.track.is_auto()
            || existing.install_folder.is_some()
            || existing.custom_user_agent.is_some()
            || existing
                .description
                .as_deref()
                .is_some_and(|d| !d.is_empty())
            || existing.developer.is_some()
            || existing.release_date.is_some()
            || existing.genres.iter().any(|g| !g.trim().is_empty()))
}

/// Hydrate `(mode, process_query, folder_path, working_dir)` for a sideload
/// dialog from per-game `GameSettings`, falling back to a legacy
/// `SideloadApp::track` when `GameSettings` is left at `Auto`.
pub(super) fn initial_track_and_cwd(
    legacy_track: &SessionTrack,
    settings: Option<&GameSettings>,
) -> (TrackMode, String, String, String) {
    let cwd = settings
        .map(|s| s.working_dir.trim().to_string())
        .unwrap_or_default();
    if let Some(s) = settings
        && s.session_track_mode != SessionTrackMode::Auto
    {
        return match s.session_track_mode {
            SessionTrackMode::Auto => (TrackMode::Auto, String::new(), String::new(), cwd),
            SessionTrackMode::Process => (
                TrackMode::Process,
                s.session_track_process.clone(),
                s.session_track_folder.clone(),
                cwd,
            ),
            SessionTrackMode::Folder => (
                TrackMode::Folder,
                s.session_track_process.clone(),
                s.session_track_folder.clone(),
                cwd,
            ),
        };
    }
    match legacy_track {
        SessionTrack::Auto => (TrackMode::Auto, String::new(), String::new(), cwd),
        SessionTrack::Process { query } => (TrackMode::Process, query.clone(), String::new(), cwd),
        SessionTrack::Folder { folder } => {
            (TrackMode::Folder, String::new(), path_str(folder), cwd)
        }
    }
}

/// Persist session-tracking and Flatpak working-directory overrides into
/// `GameSettings` so `Add game / Edit app` and `Game Settings -> Launch` share
/// a single source of truth.
pub(super) fn apply_track_and_cwd_settings(
    b: &Backend,
    id: &GameId,
    track: &SessionTrack,
    working_dir: Option<&str>,
) {
    match track {
        SessionTrack::Auto => {
            b.settings.set_game_value(id, "iroriSessionTrackMode", None);
            b.settings
                .set_game_value(id, "iroriSessionTrackProcess", None);
            b.settings
                .set_game_value(id, "iroriSessionTrackFolder", None);
        }
        SessionTrack::Process { query } => {
            b.settings.set_game_value(
                id,
                "iroriSessionTrackMode",
                Some(serde_json::Value::String(
                    SessionTrackMode::Process.as_str().into(),
                )),
            );
            b.settings.set_game_value(
                id,
                "iroriSessionTrackProcess",
                Some(serde_json::Value::String(query.clone())),
            );
            b.settings
                .set_game_value(id, "iroriSessionTrackFolder", None);
        }
        SessionTrack::Folder { folder } => {
            b.settings.set_game_value(
                id,
                "iroriSessionTrackMode",
                Some(serde_json::Value::String(
                    SessionTrackMode::Folder.as_str().into(),
                )),
            );
            b.settings
                .set_game_value(id, "iroriSessionTrackProcess", None);
            b.settings.set_game_value(
                id,
                "iroriSessionTrackFolder",
                Some(serde_json::Value::String(path_str(folder))),
            );
        }
    }
    let cwd_val = working_dir
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| serde_json::Value::String(s.to_string()));
    b.settings.set_game_value(id, "iroriWorkingDir", cwd_val);
}

impl SideloadDialog {
    pub(super) fn collect_track(&self, cx: &App) -> SessionTrack {
        match self.track_mode {
            TrackMode::Auto => SessionTrack::Auto,
            TrackMode::Process => SessionTrack::Process {
                query: text(&self.track_process, cx),
            },
            TrackMode::Folder => SessionTrack::Folder {
                folder: optional_text(&self.track_folder, cx)
                    .map(PathBuf::from)
                    .unwrap_or_default(),
            },
        }
    }

    pub(super) fn track_readiness_error(&self, cx: &App) -> Option<SharedString> {
        match self.track_mode {
            TrackMode::Auto => None,
            TrackMode::Process => (text(&self.track_process, cx).chars().count() < 3)
                .then(|| t("library.sideload.error.track_process_short")),
            TrackMode::Folder => text(&self.track_folder, cx)
                .is_empty()
                .then(|| t("library.sideload.error.track_folder_required")),
        }
    }

    pub(super) fn render_track_control(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let options: [(TrackMode, &'static str, SharedString); 3] = [
            (
                TrackMode::Auto,
                "track-mode-auto",
                t("library.sideload.track.auto"),
            ),
            (
                TrackMode::Process,
                "track-mode-process",
                t("library.sideload.track.process"),
            ),
            (
                TrackMode::Folder,
                "track-mode-folder",
                t("library.sideload.track.folder"),
            ),
        ];
        let pills = options.into_iter().map(|(mode, id, label)| {
            track_pill(SharedString::new_static(id), self.track_mode == mode, cx)
                .flex_1()
                .w_0()
                .min_w_0()
                .justify_center()
                .py_1()
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.track_mode != mode {
                        this.track_mode = mode;
                        this.error = None;
                        cx.notify();
                    }
                }))
        });
        let rail = h_flex()
            .id("sideload-track-rail")
            .w_full()
            .p_0p5()
            .gap_0p5()
            .rounded_full()
            .bg(c.secondary.opacity(0.42))
            .border_1()
            .border_color(c.hairline)
            .children(pills);

        let mut col = v_flex().w_full().gap_2().child(rail);
        match self.track_mode {
            TrackMode::Auto => {}
            TrackMode::Process => {
                col = col
                    .child(Input::new(&self.track_process))
                    .child(muted_xs(t("library.sideload.track.process_hint"), cx));
            }
            TrackMode::Folder => {
                col = col
                    .child(self.path_row(
                        "browse-track-folder",
                        |t| &t.track_folder,
                        true,
                        window,
                        cx,
                    ))
                    .child(muted_xs(t("library.sideload.track.folder_hint"), cx));
            }
        }
        col.into_any_element()
    }
}
