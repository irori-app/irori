//! File pickers run on the UI thread. Profile IO runs on the backend.
use super::*;

impl ButtonMapPanel {
    pub(super) fn import_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.picker.select_file")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let Ok(task) =
                cx.update(|_, cx| irori_ui::run(cx, async move { service::import_file(&path) }))
            else {
                return;
            };
            let result = task.await;
            this.update_in(cx, |this, _, cx| this.add_layout(result.ok(), cx))
                .ok();
        })
        .detach();
    }
    pub(in crate::controller_map) fn export_layout(
        layout: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        Self::export_profile(serde_json::json!(layout), false, window, cx)
    }
    pub(super) fn export_profile(
        raw: serde_json::Value,
        yaml: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let file = if yaml {
            "irori-controller.yaml"
        } else {
            "irori-controller.json"
        };
        let rx = cx.prompt_for_new_path(std::path::Path::new("."), Some(file));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let Ok(task) = cx.update(|_, cx| {
                irori_ui::run(cx, async move {
                    match Layout::decode(&raw) {
                        Some(layout) if yaml => service::export_yaml(&path, &layout),
                        Some(layout) => service::export_file(&path, &layout),
                        None => service::export_raw(&path, &raw),
                    }
                })
            }) else {
                return;
            };
            let result = task.await;
            this.update_in(cx, |this, _, cx| {
                if let Some(s) = &mut this.studio {
                    s.file_result(result.is_ok());
                }
                this.universal.recent = None;
                this.universal.message = Some((
                    t(if result.is_ok() {
                        "settings.controller_map.universal.exported"
                    } else {
                        "settings.controller_map.universal.invalid"
                    }),
                    result.is_err(),
                ));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    pub(in crate::controller_map) fn saved_layout(
        &mut self,
        layout: &Layout,
        cx: &mut Context<Self>,
    ) {
        self.universal.recent = Some(layout.id.clone());
        self.universal.message = Some((
            t_args(
                "settings.controller_map.games.profile_created_toast",
                &[("profile", &layout.name)],
            ),
            false,
        ));
        cx.notify();
    }
    fn add_layout(&mut self, value: Option<serde_json::Value>, cx: &mut Context<Self>) {
        let state = &mut self.universal;
        state.recent = None;
        state.conflict = None;
        state.error("settings.controller_map.universal.invalid");
        if let Some(raw) = value
            && let Some(layout) = Layout::preview(&raw)
        {
            update_universal_prefs(cx, |p| {
                let same = p.profiles.contains(&raw)
                    || (raw.get("extensions").is_none()
                        && p.resolve(&layout.id).as_ref() == Some(&layout));
                if same || p.insert(raw.clone()) {
                    state.recent = Some(layout.id);
                    let key = if same {
                        "settings.controller_map.universal.exists"
                    } else {
                        "settings.controller_map.games.profile_created_toast"
                    };
                    state.message =
                        Some((t_args(key, &[("profile", layout.name.as_str())]), false));
                } else if p.choices().iter().any(|(id, _)| *id == layout.id) {
                    state.conflict = Some(raw);
                    state.error("settings.controller_map.universal.conflict");
                }
            });
        }
        cx.notify();
    }
    pub(super) fn duplicate_import(&mut self, cx: &mut Context<Self>) {
        if let Some(mut raw) = self.universal.conflict.take() {
            raw["id"] = serde_json::json!(studio::fresh_id(&Self::prefs(cx).universal));
            let suffix = format!(" · r{}", raw["revision"]);
            raw["name"] = serde_json::json!(studio::copy_title(
                raw["name"].as_str().unwrap_or_default(),
                &suffix
            ));
            self.add_layout(Some(raw), cx);
        }
    }
    pub(super) fn copy_native(&mut self, cx: &mut Context<Self>) {
        let prefs = Self::prefs(cx);
        let device = Self::active_game_pad(Self::actual_kind(cx), cx)
            .identity()
            .profile_key();
        let name = prefs
            .game_profile(prefs.active_game_profile_id())
            .map(|p| p.name.clone())
            .unwrap_or_else(|| t("settings.controller_map.games.profile_default").to_string());
        let choices = prefs.universal.choices();
        let next = (1..=65)
            .map(|i| format!("irori.native-{i}"))
            .find(|id| !choices.iter().any(|(taken, _)| taken == id));
        let name = (1..=65)
            .map(|i| {
                if i == 1 {
                    name.clone()
                } else {
                    format!("{name} · {i}")
                }
            })
            .find(|n| !choices.iter().any(|(_, taken)| taken == n))
            .unwrap_or(name);
        let raw = next
            .and_then(|id| Layout::from_native(&prefs, &device, &id, &name))
            .and_then(|l| serde_json::to_value(l).ok());
        self.add_layout(raw, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller_map::tests::open_host_in;
    use gpui_kit::{AppContext as _, TestAppContext};
    use irori_settings_schema::controller_prefs::universal::SWAP;

    #[gpui_kit::test]
    fn importing_and_previewing_future_profiles_preserves_the_active_layout(
        cx: &mut TestAppContext,
    ) {
        let (handle, host) = open_host_in(PanelMode::Games, cx);
        let panel = cx.read(|cx| host.read(cx).panel.clone());
        cx.update_window(handle, |_, w, cx| {
            panel.update(cx, |this, cx| {
                update_universal_prefs(cx, |p| p.active = SWAP.into());
                let mut raw =
                    serde_json::to_value(Preferences::default().resolve(SWAP).unwrap()).unwrap();
                raw["id"] = serde_json::json!("custom");
                this.add_layout(Some(raw.clone()), cx);
                assert_eq!(this.universal.recent.as_deref(), Some("custom"));
                this.add_layout(Some(raw.clone()), cx);
                raw["revision"] = serde_json::json!(2);
                this.add_layout(Some(raw.clone()), cx);
                assert!(matches!(this.universal.message, Some((_, true))));
                assert_eq!(this.universal.conflict.as_ref(), Some(&raw));
                this.duplicate_import(cx);
                assert!(this.universal.conflict.is_none());
                let copy = this.universal.recent.as_deref().unwrap();
                assert_ne!(copy, "custom");
                assert_eq!(
                    backend(cx)
                        .settings
                        .app()
                        .controller
                        .universal
                        .resolve(copy)
                        .unwrap()
                        .revision,
                    2
                );
                raw["id"] = serde_json::json!("future");
                raw["extensions"] = serde_json::json!({"v2":{}});
                this.add_layout(Some(raw), cx);
                this.choose(Field::Profile, "future".into(), w, cx);
                assert_eq!(this.universal.preview_id.as_deref(), Some("future"));
                let app = backend(cx).settings.app();
                assert_eq!(app.controller.universal.active, SWAP);
                assert_eq!(app.controller.universal.profiles.len(), 3);
                assert_eq!(
                    app.controller.universal.resolve("custom").unwrap().revision,
                    1
                );
                assert!(app.controller.universal.resolve("future").is_none());
            });
        })
        .unwrap();
    }
}
