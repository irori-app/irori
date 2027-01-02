//! Prepare the native environment, then switch only once the launch is ready.
use crate::universal::{Route, Session};
use irori_core::{LaunchEnvironment, LaunchPlan};
use irori_settings_schema::{
    GameSettings,
    controller_prefs::{
        self, ControllerPrefs,
        universal::{Mode, mode},
    },
};

/// Keep the existing native environment for store preparation. External modes
/// only mutate the live device after launch preparation has succeeded.
pub(super) struct ControlPlan<'a> {
    prefs: &'a ControllerPrefs,
    game: &'a GameSettings,
    managed: bool,
    mode: Mode,
    native: Option<Session>,
}
impl<'a> ControlPlan<'a> {
    pub(super) fn prepare(
        prefs: &'a ControllerPrefs,
        game: &'a GameSettings,
        managed: bool,
        env: &mut LaunchEnvironment,
    ) -> Self {
        let mut mode = mode(&prefs.universal.mode, &game.controller_backend);
        if mode == Mode::Auto
            && game.universal_profile.is_empty()
            && prefs.universal.active.is_empty()
        {
            mode = Mode::Native;
        }
        let native = (mode == Mode::Native).then(Session::native);
        let plan = Self {
            prefs,
            game,
            managed,
            mode,
            native,
        };
        if plan.native.as_ref().is_some_and(|s| s.route.native()) {
            plan.merge(&mut env.env);
        }
        plan
    }
    fn merge(&self, env: &mut std::collections::BTreeMap<String, String>) {
        if self.managed
            && let Some(sdl) = self
                .prefs
                .sdl_gamecontrollerconfig_for_override(Some(&self.game.controller_profile))
        {
            controller_prefs::merge_sdl_gamecontrollerconfig(env, &sdl);
        }
    }
    pub(super) async fn start(self, plan: &mut LaunchPlan, can_follow: bool) -> Session {
        if let Some(native) = self.native {
            return native;
        }
        let session = Session::start(
            self.mode,
            &self.prefs.universal,
            &self.game.universal_profile,
            can_follow && plan.watch.is_none(),
        )
        .await;
        if session.route == Route::Fallback {
            self.merge(&mut plan.command.env);
        }
        session
    }
}

#[cfg(test)]
mod controller_tests {
    use super::*;
    use irori_core_io::process::CommandSpec;
    use irori_settings_schema::controller_prefs::{GAME_PROFILE_OFF, SdlControllerProfile};

    #[tokio::test]
    async fn native_fallback_preserves_user_sdl_and_respects_native_off() {
        let mut prefs = ControllerPrefs::default();
        prefs.universal.mode = "auto".into();
        prefs.sdl_profiles.insert(
            "pad".into(),
            SdlControllerProfile {
                guid: "030000004c050000e60c000011810000".into(),
                name: "pad".into(),
                base_mapping: "a:b0,b:b1,x:b2,y:b3".into(),
            },
        );
        prefs.calibrations.insert(
            "pad".into(),
            [
                ("south".into(), "east".into()),
                ("east".into(), "south".into()),
            ]
            .into(),
        );
        let key = "SDL_GAMECONTROLLERCONFIG";
        for (mode, native, route, remapped) in [
            ("", "default", Route::Native, true),
            ("external", "default", Route::Fallback, true),
            ("native", "default", Route::Native, true),
            ("external", GAME_PROFILE_OFF, Route::Fallback, false),
            ("off", "default", Route::Off, false),
        ] {
            let game = GameSettings {
                controller_backend: mode.into(),
                controller_profile: native.into(),
                ..Default::default()
            };
            let mut env = LaunchEnvironment::default();
            env.env.insert(key.into(), "user mapping".into());
            let preparation = ControlPlan::prepare(&prefs, &game, true, &mut env);
            let mut plan = LaunchPlan {
                command: CommandSpec::new("game"),
                track_wineserver: false,
                watch: None,
            };
            plan.command.env = env.env;
            let controls = preparation.start(&mut plan, false).await;
            assert_eq!(controls.route, route);
            let mapping = plan.command.env.get(key).unwrap();
            assert!(mapping.starts_with("user mapping"));
            assert_eq!(mapping.matches("a:b1").count(), usize::from(remapped));
            controls.restore_after_game().await.unwrap();
        }
    }
}
