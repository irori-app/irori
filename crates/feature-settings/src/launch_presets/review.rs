//! Review a sparse preset against the actual destination, including lists
//! inherited from defaults and explicit removals in a game's own settings.
use super::{preset_name, setting_label_key};
use crate::widgets::{CAPSULE_RADIUS, muted};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    notification::Notification,
    v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Window, rems,
};
use irori_core::{
    GameId, GameSettings, GameSettingsOverrides as Overrides, LaunchPreset, merged_lists,
};
use irori_ui::{
    backend,
    components::{clamped_modal_width, close_modal_button, modal_footer},
    i18n::{t, t_args},
};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq)]
enum Policy {
    Keep,
    Add,
    Replace,
}

fn prepare(
    preset: &LaunchPreset,
    own: &Overrides,
    current: &GameSettings,
    policy: Policy,
) -> LaunchPreset {
    let mut out = preset.clone();
    if policy == Policy::Replace {
        return out;
    }
    let values = serde_json::to_value(current).unwrap_or_default();
    out.values.retain(|key, value| {
        let custom = own.0.get(key);
        if policy == Policy::Keep && custom.is_some() {
            return false;
        }
        let Some(field) = merged_lists::key_field(key) else {
            return custom.is_none();
        };
        let existing: HashSet<_> = [values.get(key), custom]
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_array())
            .flatten()
            .filter_map(|v| v.get(field)?.as_str())
            .collect();
        let Some(items) = value.as_array_mut() else {
            return false;
        };
        items.retain(|v| {
            v.get(field)
                .and_then(|s| s.as_str())
                .is_some_and(|name| !existing.contains(name))
        });
        !items.is_empty()
    });
    out
}

#[derive(Clone)]
struct Target {
    game: Option<GameId>,
    title: String,
    own: Overrides,
}
struct Review {
    preset: LaunchPreset,
    keys: HashSet<&'static str>,
    policy: Policy,
    defaults: GameSettings,
    targets: Vec<Target>,
    busy: bool,
    applied: bool,
}

pub(super) fn open(
    preset: LaunchPreset,
    games: Vec<(GameId, String)>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = t_args(
        "settings.presets.dialog.title",
        &[("preset", &preset_name(&preset))],
    );
    let b = backend(cx);
    let global = games.is_empty();
    let defaults = b.settings.app().game.clone();
    let targets = if global {
        vec![Target {
            game: None,
            title: t("settings.page.game_defaults").to_string(),
            own: Overrides::diff(&GameSettings::default(), &defaults),
        }]
    } else {
        vec![]
    };
    let view = cx.new(|_| Review {
        keys: preset.keys().into_iter().collect(),
        preset,
        policy: Policy::Keep,
        defaults,
        targets,
        busy: !global,
        applied: false,
    });
    if !global {
        let task = irori_ui::run(cx, async move {
            let worker = b.clone();
            b.spawn_blocking(move || {
                games
                    .into_iter()
                    .map(|(id, title)| Target {
                        own: worker.settings.overrides(&id),
                        game: Some(id),
                        title,
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(anyhow::Error::from)
        });
        view.update(cx, |_, cx| {
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                this.update_in(cx, |this, window, cx| {
                    this.busy = false;
                    match result {
                        Ok(targets) => this.targets = targets,
                        Err(_) => {
                            window.push_notification(
                                Notification::error(t("settings.presets.apply_failed")),
                                cx,
                            );
                        }
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach()
        });
    }
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .title(title.clone())
            .w(clamped_modal_width(39., window))
            .child(view.clone())
    });
}

impl Review {
    fn selected(&self) -> LaunchPreset {
        let mut preset = self.preset.clone();
        preset
            .values
            .retain(|key, _| self.keys.contains(key.as_str()));
        preset
    }
    fn for_target(&self, target: &Target) -> LaunchPreset {
        let effective = if target.game.is_some() {
            target.own.apply(&self.defaults)
        } else {
            self.defaults.clone()
        };
        prepare(&self.selected(), &target.own, &effective, self.policy)
    }
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.targets.is_empty() {
            return;
        }
        let b = backend(cx);
        let undo = self.applied;
        let defaults = &self.defaults;
        // Check every destination before writing. Undo must never overwrite newer edits.
        let mut changes = vec![];
        for target in &self.targets {
            let preset = self.for_target(target);
            if preset.keys().is_empty() {
                continue;
            }
            if let Some(id) = &target.game {
                let after = preset.apply_to_game(defaults, &target.own);
                let current = b.settings.cached_overrides(id).unwrap_or_default();
                if b.settings.app().game != *defaults
                    || &current != if undo { &after } else { &target.own }
                {
                    window.push_notification(Notification::error(t("settings.presets.stale")), cx);
                    return;
                }
                changes.push((id, if undo { target.own.clone() } else { after }));
            } else {
                let after = preset.apply_to_defaults(defaults);
                if &b.settings.app().game != if undo { &after } else { defaults } {
                    window.push_notification(Notification::error(t("settings.presets.stale")), cx);
                    return;
                }
                b.settings
                    .update_app(|a| a.game = if undo { defaults.clone() } else { after });
            }
        }
        for (id, values) in changes {
            if undo {
                b.settings.replace_overrides_silent(id, values);
            } else {
                b.settings.replace_overrides(id, values);
            }
        }
        self.applied = !undo;
        cx.notify();
    }
}

impl Render for Review {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.applied {
            let count = self
                .targets
                .iter()
                .filter(|target| !self.for_target(target).keys().is_empty())
                .count();
            let message = if self.targets.first().is_some_and(|v| v.game.is_none()) {
                "settings.presets.applied_defaults"
            } else if self.targets.len() == 1 {
                "settings.presets.applied_game"
            } else if count == 1 {
                "settings.presets.applied_games_one"
            } else {
                "settings.presets.applied_games_other"
            };
            return v_flex()
                .gap_3()
                .child(t_args(
                    message,
                    &[
                        ("preset", &preset_name(&self.preset)),
                        ("count", &count.to_string()),
                        (
                            "title",
                            self.targets.first().map_or("", |v| v.title.as_str()),
                        ),
                    ],
                ))
                .child(modal_footer(
                    None,
                    vec![
                        Button::new("preset-undo")
                            .ghost()
                            .label(t("settings.mods_quick.undo"))
                            .on_click(cx.listener(|this, _, w, cx| this.apply(w, cx)))
                            .into_any_element(),
                        close_modal_button("preset-done", t("settings.hud.done")),
                    ],
                    cx,
                ));
        }
        let mut affected = 0;
        let mut rows = v_flex().gap_2();
        for target in &self.targets {
            let result = self.for_target(target);
            let keys = result.keys();
            affected += usize::from(!keys.is_empty());
            let names = keys
                .iter()
                .map(|k| t(setting_label_key(k)).to_string())
                .collect::<Vec<_>>()
                .join(" · ");
            rows = rows.child(
                v_flex().gap_1().child(target.title.clone()).child(
                    muted(
                        if names.is_empty() {
                            t("settings.presets.unchanged")
                        } else {
                            names.into()
                        },
                        cx,
                    )
                    .text_xs(),
                ),
            );
        }
        let mut options = h_flex().flex_wrap().gap_3();
        for (i, key) in self.preset.keys().into_iter().enumerate() {
            options = options.child(
                Checkbox::new(("preset-key", i))
                    .checked(self.keys.contains(key))
                    .label(t(setting_label_key(key)))
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        if *on {
                            this.keys.insert(key);
                        } else {
                            this.keys.remove(key);
                        }
                        cx.notify();
                    })),
            );
        }
        let mut policies = v_flex().gap_2();
        for (i, (policy, label)) in [
            (Policy::Keep, "settings.presets.keep"),
            (Policy::Add, "settings.presets.add_new"),
            (Policy::Replace, "settings.presets.replace"),
        ]
        .into_iter()
        .enumerate()
        {
            if policy == Policy::Add
                && !self
                    .keys
                    .iter()
                    .any(|k| merged_lists::key_field(k).is_some())
                && self.policy != Policy::Add
            {
                continue;
            }
            policies = policies.child(
                Checkbox::new(("preset-policy", i))
                    .label(t(label))
                    .checked(self.policy == policy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.policy = policy;
                        cx.notify();
                    })),
            );
        }
        let height = (window.bounds().size.height / window.rem_size() - 12.).clamp(6., 26.);
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .id("preset-review")
                    .max_h(rems(height))
                    .overflow_y_scroll()
                    .gap_4()
                    .child(options)
                    .child(policies)
                    .child(t("settings.setup.review"))
                    .child(rows),
            )
            .child(modal_footer(
                None,
                vec![
                    close_modal_button("review-cancel", t("settings.common.cancel")),
                    Button::new("review-apply")
                        .primary()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(if self.targets.first().is_some_and(|v| v.game.is_none()) {
                            t("settings.presets.apply_defaults")
                        } else if affected == 1 {
                            t("settings.presets.dialog.apply_one")
                        } else {
                            t_args(
                                "settings.presets.dialog.apply_other",
                                &[("count", &affected.to_string())],
                            )
                        })
                        .loading(self.busy)
                        .disabled(self.busy || affected == 0)
                        .on_click(cx.listener(|this, _, w, cx| this.apply(w, cx)))
                        .into_any_element(),
                ],
                cx,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn preserve_explicit_values_and_only_add_new_entries() {
        let mut own = Overrides::default();
        own.set("showMangohud", json!(false));
        own.set(
            "enviromentOptions",
            json!([{"key":"A","value":"old"},{"key":"B","iroriRemoved":true}]),
        );
        let mut preset = LaunchPreset::default();
        preset.values.insert("showMangohud".into(), json!(true));
        preset.values.insert(
            "enviromentOptions".into(),
            json!([{"key":"A","value":"new"},{"key":"B","value":"new"},{"key":"C","value":"new"}]),
        );
        let current = own.apply(&GameSettings::default());
        assert!(
            prepare(&preset, &own, &current, Policy::Keep)
                .keys()
                .is_empty()
        );
        let added = prepare(&preset, &own, &current, Policy::Add);
        assert_eq!(added.keys(), vec!["enviromentOptions"]);
        assert_eq!(
            added.values.get("enviromentOptions"),
            Some(&json!([{"key":"C","value":"new"}]))
        );
        assert_eq!(prepare(&preset, &own, &current, Policy::Replace), preset);
    }
}

#[cfg(test)]
#[gpui_kit::test]
fn review_and_undo_keep_custom_settings_and_later_edits(cx: &mut gpui_kit::TestAppContext) {
    let id = GameId::new(irori_core::Runner::Sideload, "wave-review");
    let game = id.clone();
    let (handle, view) = crate::ui_tests::open(cx, move |_, cx| {
        let mut preset = LaunchPreset::default();
        preset
            .values
            .insert("showMangohud".to_owned(), serde_json::json!(true));
        preset
            .values
            .insert("useGameMode".to_owned(), serde_json::json!(true));
        let b = backend(cx);
        let mut own = Overrides::default();
        own.set("useGameMode", serde_json::json!(false));
        b.settings.replace_overrides(&game, own.clone());
        Review {
            keys: preset.keys().into_iter().collect(),
            policy: Policy::Keep,
            preset,
            targets: vec![Target {
                game: Some(game),
                title: "Test".into(),
                own,
            }],
            defaults: b.settings.app().game.clone(),
            busy: false,
            applied: false,
        }
    });
    cx.update_window(handle, |_, w, cx| {
        let b = backend(cx);
        view.update(cx, |v, cx| {
            v.apply(w, cx);
            assert!(v.applied);
            let values = b.settings.overrides(&id);
            assert_eq!(values.0.get("showMangohud"), Some(&serde_json::json!(true)));
            assert_eq!(values.0.get("useGameMode"), Some(&serde_json::json!(false)));
            v.apply(w, cx);
            assert!(!v.applied);
            assert_eq!(
                b.settings.overrides(&id),
                v.targets.first().expect("target").own
            );
            v.apply(w, cx);
            b.settings
                .set_game_value(&id, "useGameMode", Some(serde_json::json!(true)));
            v.apply(w, cx);
            assert!(v.applied);
            assert_eq!(
                b.settings.overrides(&id).0.get("useGameMode"),
                Some(&serde_json::json!(true))
            );
            b.settings
                .replace_overrides_silent(&id, Overrides::default());
        });
    })
    .expect("test window");
}
