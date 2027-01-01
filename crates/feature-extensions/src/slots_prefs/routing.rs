//! Appearance changes are edge-triggered. Repainting, toggling settings and
//! repeated monitor notifications are not reasons to reapply a saved look.
use super::{apply_pack_slots_live, can_edit_appearance, save_appearance};
use gpui_kit::{App, Task, Window, component::WindowExt as _};
use irori_settings_schema::settings::{ProfilePolicy, ThemeProfile, UiPrefs};
use irori_ui::{
    backend,
    i18n::t,
    toast::{notify_error, notify_success},
};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Desk,
    Portable,
    Couch,
    Dock,
}

impl Mode {
    pub(super) const ALL: [Self; 4] = [Self::Desk, Self::Portable, Self::Couch, Self::Dock];

    pub(super) fn route_id(self) -> &'static str {
        match self {
            Self::Desk => "desktop",
            Self::Portable => "portable",
            Self::Couch => "bigpicture",
            Self::Dock => "multidisplay",
        }
    }

    pub(super) fn label_key(self) -> &'static str {
        match self {
            Self::Desk => "addons.mix.desk",
            Self::Portable => "addons.mix.portable",
            Self::Couch => "addons.mix.couch",
            Self::Dock => "addons.mix.dock",
        }
    }

    fn detect(big: bool, portable: bool, multiple: bool, policy: &ProfilePolicy) -> Self {
        if multiple && policy.routes.contains_key(Self::Dock.route_id()) {
            Self::Dock
        } else if portable && policy.routes.contains_key(Self::Portable.route_id()) {
            Self::Portable
        } else if big {
            Self::Couch
        } else {
            Self::Desk
        }
    }
}

#[derive(Default)]
pub struct ProfileRouter {
    previous: Option<Mode>,
    pending: Option<Task<()>>,
}

#[derive(Clone)]
struct Switch {
    policy: ProfilePolicy,
    source: ThemeProfile,
    target: ThemeProfile,
}

impl Switch {
    fn new(mode: Mode, ui: &UiPrefs) -> Option<Self> {
        let name = ui.profile_policy.routes.get(mode.route_id())?;
        let target = ui.theme_profiles.iter().find(|p| &p.name == name)?;
        if ui.profile_policy.active.as_ref() == Some(name) {
            return None;
        }
        Some(Self {
            policy: ui.profile_policy.clone(),
            source: ThemeProfile::capture(String::new(), ui),
            target: target.clone(),
        })
    }
    fn apply_route(&self, ui: &mut UiPrefs) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.policy == ui.profile_policy
                && self.source == ThemeProfile::capture(String::new(), ui)
                && ui.theme_profiles.contains(&self.target),
            "appearance changed during automatic profile switch"
        );
        self.target.restore(ui);
        ui.profile_policy.active = Some(self.target.name.clone());
        Ok(())
    }
}

impl ProfileRouter {
    fn transition(&mut self, mode: Mode, ui: &UiPrefs, editing: bool) -> Option<Switch> {
        if self.previous.replace(mode) == Some(mode) {
            return None;
        }
        self.pending = None;
        if editing {
            return None;
        }
        Switch::new(mode, ui)
    }

    /// Editing the rule for the current mode is not a transition into that mode.
    pub fn rebase(&mut self, big: bool, policy: &ProfilePolicy, cx: &App) {
        self.pending = None;
        self.previous = (!policy.routes.is_empty()).then(|| Self::context(big, policy, cx));
    }

    fn context(big: bool, policy: &ProfilePolicy, cx: &App) -> Mode {
        Mode::detect(
            big,
            irori_core::platform::in_steam_gamepad_ui(),
            cx.displays().len() > 1,
            policy,
        )
    }

    pub fn observe(&mut self, big: bool, window: &mut Window, cx: &mut App) {
        let b = backend(cx);
        let ui = &b.settings.app().ui;
        if ui.profile_policy.routes.is_empty() {
            self.pending = None;
            self.previous = None;
            return;
        }
        let mode = Self::context(big, &ui.profile_policy, cx);
        let busy = window.has_active_dialog(cx) || !can_edit_appearance(&b, cx);
        let Some(request) = self.transition(mode, ui, busy) else {
            return;
        };
        self.pending = Some(window.spawn(cx, async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let selected = request.target.name.clone();
            let Ok(Some(queued)) = cx.update(|window, cx| {
                if window.has_active_dialog(cx) || !can_edit_appearance(&b, cx) {
                    return None;
                }
                Some(save_appearance(cx, move |ui| request.apply_route(ui)))
            }) else {
                return;
            };
            let result = queued.await;
            if let Err(err) = cx.update(|w, cx| {
                if let Err(error) = result {
                    notify_error(t("addons.mix.title"), &error, w, cx);
                    return;
                }
                let ui = &b.settings.app().ui;
                if ui.profile_policy.active.as_ref() != Some(&selected) {
                    return;
                }
                apply_pack_slots_live(
                    &b,
                    irori_ui::hooks::pack_apply_callbacks(cx),
                    ui.pack_slots.clone(),
                    w,
                    cx,
                );
                irori_ui::theme::apply(ui, Some(w), cx);
                cx.refresh_windows();
                notify_success(
                    format!(
                        "{} · {} → {selected}",
                        t("addons.mix.automatic"),
                        t(mode.label_key())
                    ),
                    w,
                    cx,
                );
            }) {
                tracing::debug!("profile switch window closed: {err:#}");
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_is_one_edge_and_manual_or_modal_edits_win() {
        let mut ui = UiPrefs::default();
        for mode in Mode::ALL {
            let mut p = ThemeProfile::capture(mode.label_key().into(), &ui);
            p.accent = mode.label_key().into();
            ui.profile_policy
                .routes
                .insert(mode.route_id().into(), p.name.clone());
            ui.theme_profiles.push(p);
        }
        let mut controller = ProfileRouter::default();
        let mode = |big, handheld, extra| Mode::detect(big, handheld, extra, &ui.profile_policy);
        assert_eq!(mode(true, true, true), Mode::Dock);
        assert_eq!(mode(true, true, false), Mode::Portable);
        assert_eq!(mode(true, false, false), Mode::Couch);
        assert_eq!(mode(false, false, false), Mode::Desk);
        let draft = ui.clone();
        assert!(controller.transition(Mode::Desk, &ui, true).is_none());
        assert!(controller.transition(Mode::Desk, &ui, false).is_none());
        assert_eq!(draft, ui);
        let pending = controller.transition(Mode::Dock, &ui, false).unwrap();
        ui.accent_color = "manual".into();
        assert!(pending.apply_route(&mut ui).is_err());
        assert_eq!(ui.accent_color, "manual");
        assert!(controller.transition(Mode::Dock, &ui, false).is_none());
        let next = controller.transition(Mode::Portable, &ui, false).unwrap();
        next.apply_route(&mut ui).unwrap();
        assert_eq!(ui.accent_color, Mode::Portable.label_key());
        for _ in 0..50 {
            assert!(controller.transition(Mode::Portable, &ui, false).is_none());
        }
        assert!(controller.transition(Mode::Dock, &ui, true).is_none());
        assert_eq!(ui.accent_color, Mode::Portable.label_key());
    }
    #[gpui_kit::test]
    fn binding_a_profile_is_not_a_mode_change(cx: &mut gpui_kit::TestAppContext) {
        let mut ui = UiPrefs::default();
        ui.theme_profiles
            .push(ThemeProfile::capture("TV".into(), &ui));
        ui.profile_policy
            .routes
            .insert("bigpicture".into(), "TV".into());
        let mut router = ProfileRouter::default();
        cx.update(|cx| router.rebase(true, &ui.profile_policy, cx));
        assert!(router.transition(Mode::Couch, &ui, false).is_none());
        assert!(router.transition(Mode::Desk, &ui, false).is_none());
        assert!(router.transition(Mode::Couch, &ui, false).is_some());
    }
}
