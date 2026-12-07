//! Editable Wine prefix location state, folder picker, and reset helpers for
//! third-party launcher setup.

use std::path::{Path, PathBuf};

use gpui_kit::component::input::{InputEvent, InputState};

use super::*;

/// Where `launcher`'s default prefix lives, honoring `wine_prefixes_root()`.
pub(super) fn default_prefix_for(launcher: Launcher, cx: &App) -> PathBuf {
    if let Some(store) = launchers_store(cx) {
        return store.default_prefix(launcher);
    }
    models(cx)
        .settings
        .read(cx)
        .app
        .wine_prefixes_root()
        .join(launcher.display_name())
}

/// Shorten a path inside the user's home directory to `~/...` while preserving
/// exact round-trip expansion via `irori_core::paths::expand_home`.
pub(super) fn shorten_home_path(path: &Path) -> String {
    let home = irori_runtime::locations::home();
    if !home.as_os_str().is_empty()
        && home != Path::new("/")
        && let Ok(rel) = path.strip_prefix(&home)
    {
        if rel.as_os_str().is_empty() {
            return "~".to_string();
        }
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

/// Resolve the user's prefix field into an optional custom override for
/// [`LaunchersStore::set_up`]. Returns `None` when the field is empty or
/// resolves to `default_prefix`, preserving the default 1-click setup behavior.
pub(super) fn prefix_override(input: &str, default_prefix: &Path) -> Option<PathBuf> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if irori_core::paths::expand_home(trimmed) == default_prefix {
        return None;
    }
    Some(PathBuf::from(trimmed))
}

/// Whether the editable prefix input differs from `default_prefix` (showing the
/// 1-click Reset button, including when the user cleared the field).
pub(super) fn is_prefix_edited(input: &str, default_prefix: &Path) -> bool {
    let trimmed = input.trim();
    trimmed.is_empty() || irori_core::paths::expand_home(trimmed) != default_prefix
}

pub(super) struct InitialPrefixInputs {
    pub inputs: HashMap<Launcher, Entity<InputState>>,
    pub defaults: HashMap<Launcher, PathBuf>,
    pub subscriptions: Vec<Subscription>,
}

impl LaunchersSection {
    pub(super) fn init_prefix_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> InitialPrefixInputs {
        let mut inputs = HashMap::new();
        let mut defaults = HashMap::new();
        let mut subscriptions = Vec::new();
        if cfg!(windows) {
            return InitialPrefixInputs {
                inputs,
                defaults,
                subscriptions,
            };
        }
        for launcher in Launcher::ALL {
            let default = default_prefix_for(launcher, cx);
            let display = shorten_home_path(&default);
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(display.clone())
                    .default_value(display)
            });
            subscriptions.push(cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
            inputs.insert(launcher, input);
            defaults.insert(launcher, default);
        }
        InitialPrefixInputs {
            inputs,
            defaults,
            subscriptions,
        }
    }

    /// Custom prefix to pass to [`LaunchersStore::set_up`], or `None` when
    /// using the launcher's default prefix.
    pub(super) fn chosen_prefix(&self, launcher: Launcher, cx: &App) -> Option<PathBuf> {
        if cfg!(windows) {
            return None;
        }
        let input = self.prefix_inputs.get(&launcher)?;
        let raw = input.read(cx).value();
        let default = default_prefix_for(launcher, cx);
        prefix_override(raw.as_ref(), &default)
    }

    /// Keep unedited prefix inputs in sync when the user changes their default
    /// Wine prefixes root in Settings, while preserving custom edits.
    pub(super) fn sync_default_prefixes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(windows) {
            cx.notify();
            return;
        }
        for launcher in Launcher::ALL {
            let new_default = default_prefix_for(launcher, cx);
            let old_default = self
                .default_prefixes
                .insert(launcher, new_default.clone())
                .unwrap_or_else(|| new_default.clone());
            if old_default == new_default {
                continue;
            }
            let Some(input) = self.prefix_inputs.get(&launcher) else {
                continue;
            };
            let current = input.read(cx).value().to_string();
            let was_default = !is_prefix_edited(&current, &old_default);
            let display = shorten_home_path(&new_default);
            input.update(cx, |state, cx| {
                state.set_placeholder(display.clone(), window, cx);
                if was_default {
                    state.set_value(display, window, cx);
                }
            });
        }
        cx.notify();
    }

    /// Set `launcher`'s prefix input to `path` (from the folder picker).
    pub(super) fn set_prefix_input(
        &mut self,
        launcher: Launcher,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let display = shorten_home_path(path);
        if let Some(input) = self.prefix_inputs.get(&launcher) {
            input.update(cx, |state, cx| state.set_value(display, window, cx));
        }
        cx.notify();
    }

    /// Reset `launcher`'s prefix input back to its default location in 1 click.
    pub(super) fn reset_prefix(
        &mut self,
        launcher: Launcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default = default_prefix_for(launcher, cx);
        let display = shorten_home_path(&default);
        if let Some(input) = self.prefix_inputs.get(&launcher) {
            input.update(cx, |state, cx| {
                state.set_placeholder(display.clone(), window, cx);
                state.set_value(display, window, cx);
            });
        }
        self.default_prefixes.insert(launcher, default);
        cx.notify();
    }

    /// Open a native folder picker to choose a custom prefix location before
    /// setting up `launcher`.
    pub(super) fn browse_prefix(
        &mut self,
        launcher: Launcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t_args(
                "manage.launchers.prefix.browse_prompt",
                &[("launcher", launcher.display_name())],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_prefix_input(launcher, &dir, window, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_override_returns_none_for_default_and_some_for_custom() {
        let default = PathBuf::from("/mnt/games/Prefixes/Battle.net");
        assert_eq!(
            prefix_override("/mnt/games/Prefixes/Battle.net", &default),
            None
        );
        assert_eq!(
            prefix_override("  /mnt/games/Prefixes/Battle.net  ", &default),
            None
        );
        assert_eq!(prefix_override("", &default), None);
        assert_eq!(prefix_override("   ", &default), None);
        assert_eq!(
            prefix_override("/mnt/ssd/BattleNet", &default),
            Some(PathBuf::from("/mnt/ssd/BattleNet"))
        );
        assert_eq!(
            prefix_override("  relative/bad  ", &default),
            Some(PathBuf::from("relative/bad"))
        );
    }

    #[test]
    fn prefix_override_and_edited_recognize_tilde_shortened_default() {
        let home = irori_core::paths::expand_home("~");
        if !home.is_absolute() {
            return;
        }
        let default = home.join("Games/Prefixes/EA app");
        let shortened = shorten_home_path(&default);
        assert_eq!(shortened, "~/Games/Prefixes/EA app");
        assert_eq!(prefix_override(&shortened, &default), None);
        assert!(!is_prefix_edited(&shortened, &default));
        assert!(!is_prefix_edited(&default.display().to_string(), &default));

        assert!(is_prefix_edited("~/Other/EA app", &default));
        assert_eq!(
            prefix_override("~/Other/EA app", &default),
            Some(PathBuf::from("~/Other/EA app"))
        );
        // Clearing the input shows Reset so 1 click restores the default text.
        assert!(is_prefix_edited("", &default));
        assert_eq!(prefix_override("", &default), None);
    }
}
