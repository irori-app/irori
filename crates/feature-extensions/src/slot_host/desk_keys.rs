//! Restore desktop shortcuts only for installed, unchanged grants. Session overrides stay local.
use super::*;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};
use irori_extensions::shortcuts::{Binding, Slots};
use irori_ui::components::CAPSULE_RADIUS;

#[derive(Default, Clone)]
struct Choices {
    keys: [Option<SidebarCommand>; 3],
    saved: Slots,
    pending: Option<(usize, SidebarCommand)>,
    busy: bool,
}
impl Global for Choices {}

fn change(cx: &mut App, mutate: impl FnOnce(&mut Choices)) {
    let mut choices = cx.try_global::<Choices>().cloned().unwrap_or_default();
    mutate(&mut choices);
    cx.set_global(choices);
    cx.refresh_windows();
}

pub(super) fn restore_keys(cx: &mut App) {
    if cx.try_global::<Choices>().is_some()
        || cx.try_global::<AppState>().is_none()
        || is_ext_suppressed(cx)
        || !has_potential_slot_extension(UiSlotKind::SidebarPage, cx)
        || palette_commands(cx).is_empty()
    {
        return;
    }
    cx.set_global(Choices {
        busy: true,
        ..Default::default()
    });
    let b = backend(cx);
    let revision = b.ext_host.extension_revision();
    let task = run(cx, async move {
        let store = crate::ops::consent_store(&b);
        b.spawn_blocking(move || store.desktop_shortcuts()).await?
    });
    cx.spawn(async move |cx| {
        let saved = task.await;
        cx.update(|cx| {
            let host = &backend(cx).ext_host;
            let mut choices = cx.try_global::<Choices>().cloned().unwrap_or_default();
            choices.busy = false;
            match saved {
                Ok(keys) if revision == host.extension_revision() && !is_ext_suppressed(cx) => {
                    let commands = palette_commands(cx);
                    choices.keys = keys.each_ref().map(|key| {
                        let key = key.as_ref()?;
                        if host.dev_session_grant(&key.extension).is_some() {
                            return None;
                        }
                        commands
                            .iter()
                            .find(|c| {
                                c.matches_command(&key.extension, &key.action)
                                    && c.label == key.label
                            })
                            .cloned()
                    });
                    choices.saved = keys;
                }
                Err(e) => tracing::warn!("Unable to read extension shortcuts: {e:#}"),
                _ => {}
            }
            cx.set_global(choices);
            cx.refresh_windows();
        });
    })
    .detach();
}

fn persist_keys(cx: &mut App) {
    let Some(keys) = cx.try_global::<Choices>().map(|p| p.saved.clone()) else {
        return;
    };
    let b = backend(cx);
    let task = run(cx, async move {
        let store = crate::ops::consent_store(&b);
        b.spawn_blocking(move || store.save_desktop_shortcuts(&keys))
            .await?
    });
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            tracing::warn!("Unable to save extension shortcuts: {e:#}");
        }
        cx.update(|cx| change(cx, |prefs| prefs.busy = false));
    })
    .detach();
}

pub fn invoke(slot: usize, window: &mut Window, cx: &mut App) -> bool {
    let Some(command) = cx
        .try_global::<Choices>()
        .and_then(|p| p.keys.get(slot))
        .and_then(Option::as_ref)
        .cloned()
    else {
        return false;
    };
    if !palette_commands(cx).contains(&command) {
        return false;
    }
    run_palette_command(command, window, cx);
    true
}

pub(crate) fn buttons(
    command: &SidebarCommand,
    grant: Option<&irori_extensions::ExtensionGrant>,
    cx: &App,
) -> AnyElement {
    let choices = cx.try_global::<Choices>();
    let modifier = if cfg!(target_os = "macos") {
        "⌘⇧"
    } else {
        "Ctrl+⇧"
    };
    h_flex()
        .flex_wrap()
        .gap_1()
        .children((0..3).map(|slot| {
            let cmd = command.clone();
            let selected = choices.and_then(|p| p.keys[slot].as_ref()) == Some(command);
            let binding =
                grant.and_then(|g| Binding::for_grant(g, cmd.id.clone(), cmd.label.clone()).ok());
            let conflict = choices
                .and_then(|p| p.keys[slot].as_ref())
                .filter(|old| *old != command);
            let confirm = choices
                .and_then(|p| p.pending.as_ref())
                .is_some_and(|(n, c)| *n == slot && c == command);
            let mut label = format!("{modifier}{}", ["J", "K", "L"][slot]);
            if let Some(old) = conflict {
                if confirm {
                    label = format!("{label} · {} → {} ?", old.label, cmd.label);
                } else {
                    label.push_str(" ⇄");
                }
            }
            let needs_confirm = conflict.is_some() && !confirm;
            let button = Button::new(ElementId::Name(
                format!("bind-{}-{}-{slot}", cmd.ext, cmd.id).into(),
            ))
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(label)
            .disabled(choices.is_some_and(|p| p.busy));
            let button = if selected {
                button.outline()
            } else {
                button.ghost()
            };
            button.on_click(move |_, _, cx| {
                if !palette_commands(cx).contains(&cmd)
                    || cx.try_global::<Choices>().is_some_and(|p| p.busy)
                {
                    return;
                }
                if needs_confirm {
                    change(cx, |prefs| prefs.pending = Some((slot, cmd.clone())));
                    return;
                }
                let dev = backend(cx).ext_host.dev_session_grant(&cmd.ext).is_some();
                change(cx, |prefs| {
                    prefs.pending = None;
                    for (i, choice) in prefs.keys.iter_mut().enumerate() {
                        if choice.as_ref() == Some(&cmd) {
                            *choice = None;
                            if !dev {
                                prefs.saved[i] = None;
                            }
                        }
                    }
                    if !selected {
                        prefs.keys[slot] = Some(cmd.clone());
                        if !dev {
                            prefs.saved[slot] = binding.clone();
                        }
                    }
                    prefs.busy = !dev;
                });
                if !dev {
                    persist_keys(cx);
                }
            })
        }))
        .into_any_element()
}

pub fn restore_library(cx: &mut App) {
    super::placement::restore_route(&irori_ui::nav::Route::Library, cx);
}

/// Maximum declarative keybindings honored per extension.
pub const MAX_EXT_KEYBINDINGS: usize = 16;

/// Validated declarative extension keybinding entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeclarativeKeybinding {
    pub ext_id: String,
    pub command: String,
    pub normalized_key: String,
    pub when_global_key: Option<String>,
    pub label: String,
}

/// Runtime registry for declarative extension keybindings (`<= 16` per ext),
/// enforcing reserved shortcuts at BOTH manifest check and runtime keypress,
/// evaluating global `when` keys against published global data, and supporting
/// per-binding user enable/disable toggles.
#[derive(Debug, Default, Clone)]
pub(crate) struct DeclarativeKeyRegistry {
    bindings: Vec<DeclarativeKeybinding>,
    disabled: HashSet<(String, String)>,
}

impl Global for DeclarativeKeyRegistry {}

impl DeclarativeKeyRegistry {
    pub fn register(
        &mut self,
        ext_id: &str,
        command: &str,
        raw_key: &str,
        when_global_key: Option<String>,
        label: String,
    ) -> anyhow::Result<()> {
        let existing_for_ext = self.bindings.iter().filter(|b| b.ext_id == ext_id).count();
        anyhow::ensure!(
            existing_for_ext < MAX_EXT_KEYBINDINGS,
            "extension `{ext_id}` exceeds {MAX_EXT_KEYBINDINGS} keybindings"
        );
        let normalized_key = irori_extensions::dx::lint::normalize_keybinding(raw_key)?;
        if let Some(w) = &when_global_key {
            anyhow::ensure!(
                !w.starts_with("game.") && !w.starts_with("selected."),
                "keybinding `when` must only read global extension data"
            );
        }
        self.bindings.push(DeclarativeKeybinding {
            ext_id: ext_id.to_owned(),
            command: command.to_owned(),
            normalized_key,
            when_global_key,
            label,
        });
        Ok(())
    }

    pub fn toggle_binding(&mut self, ext_id: &str, command: &str, enabled: bool) {
        let key = (ext_id.to_owned(), command.to_owned());
        if enabled {
            self.disabled.remove(&key);
        } else {
            self.disabled.insert(key);
        }
    }

    pub fn bindings(&self) -> &[DeclarativeKeybinding] {
        &self.bindings
    }

    pub fn is_enabled(&self, ext_id: &str, command: &str) -> bool {
        !self
            .disabled
            .contains(&(ext_id.to_owned(), command.to_owned()))
    }

    /// Match a raw runtime keystroke (e.g. `"Ctrl+Shift+R"`), re-validating
    /// normalization + reserved-shortcut rejection at keypress time and checking
    /// optional global `when` truthiness against `global_ext_data`.
    pub fn resolve_keypress(
        &self,
        raw_key: &str,
        global_ext_data: &std::collections::BTreeMap<
            String,
            std::collections::BTreeMap<String, serde_json::Value>,
        >,
    ) -> Option<&DeclarativeKeybinding> {
        let norm = irori_extensions::dx::lint::normalize_keybinding(raw_key).ok()?;
        self.bindings.iter().find(|b| {
            if b.normalized_key != norm
                || self
                    .disabled
                    .contains(&(b.ext_id.clone(), b.command.clone()))
            {
                return false;
            }
            match &b.when_global_key {
                None => true,
                Some(k) => global_ext_data
                    .get(&b.ext_id)
                    .and_then(|m| m.get(k))
                    .is_some_and(|v| match v {
                        serde_json::Value::Bool(flag) => *flag,
                        serde_json::Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
                        serde_json::Value::String(s) => !s.is_empty(),
                        _ => false,
                    }),
            }
        })
    }
}

/// Dispatch a runtime shell keystroke against registered declarative extension
/// keybindings. Blocks reserved shortcuts and single-key presses at runtime.
pub fn invoke_declarative_key(ks: &gpui_kit::Keystroke, window: &mut Window, cx: &mut App) -> bool {
    let m = &ks.modifiers;
    if !(m.control || m.alt) || m.platform || m.function || is_ext_suppressed(cx) {
        return false;
    }
    let Some(reg) = cx.try_global::<DeclarativeKeyRegistry>() else {
        return false;
    };
    if reg.bindings.is_empty() {
        return false;
    }
    let mut parts = Vec::with_capacity(4);
    if m.control {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if m.shift {
        parts.push("shift");
    }
    parts.push(ks.key.as_str());
    let raw = parts.join("+");
    let empty = std::collections::BTreeMap::new();
    let global_data = cx
        .try_global::<super::desk_policy::GameFieldsGlobal>()
        .and_then(|g| g.game_data.get("__global__"))
        .unwrap_or(&empty);
    let Some(hit) = reg.resolve_keypress(&raw, global_data).cloned() else {
        return false;
    };
    let Some(cmd) = palette_commands(cx)
        .into_iter()
        .find(|c| c.matches_command(&hit.ext_id, &hit.command))
    else {
        return false;
    };
    run_palette_command(cmd, window, cx);
    true
}

pub(crate) fn sync_declarative_bindings(
    entries: Vec<(String, String, String, Option<String>, String)>,
    cx: &mut App,
) {
    let mut reg = cx
        .try_global::<DeclarativeKeyRegistry>()
        .cloned()
        .unwrap_or_default();
    reg.bindings.clear();
    for (ext_id, command, raw_key, when_key, label) in entries {
        if let Err(err) = reg.register(&ext_id, &command, &raw_key, when_key, label) {
            tracing::warn!(ext_id = %ext_id, error = %err, "ignoring invalid extension keybinding");
        }
    }
    cx.set_global(reg);
}

pub(crate) fn render_declarative_keybindings(ext_id: &str, cx: &App) -> Option<AnyElement> {
    let reg = cx.try_global::<DeclarativeKeyRegistry>()?;
    let rows: Vec<_> = reg
        .bindings()
        .iter()
        .filter(|b| b.ext_id == ext_id)
        .cloned()
        .collect();
    if rows.is_empty() {
        return None;
    }
    let items: Vec<AnyElement> = rows
        .into_iter()
        .enumerate()
        .map(|(i, b)| {
            let enabled = reg.is_enabled(&b.ext_id, &b.command);
            let (eid, cmd) = (b.ext_id.clone(), b.command.clone());
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .child(format!("{} ({})", b.label, b.normalized_key)),
                )
                .child(
                    gpui_kit::component::switch::Switch::new(ElementId::Name(
                        format!("ext-decl-key-{i}").into(),
                    ))
                    .checked(enabled)
                    .on_click(move |checked: &bool, _, cx| {
                        use gpui_kit::BorrowAppContext as _;
                        let on = *checked;
                        let (eid, cmd) = (eid.clone(), cmd.clone());
                        cx.update_global::<DeclarativeKeyRegistry, _>(|r, _| {
                            r.toggle_binding(&eid, &cmd, on);
                        });
                    }),
                )
                .into_any_element()
        })
        .collect();
    Some(
        v_flex()
            .w_full()
            .gap_1p5()
            .children(items)
            .into_any_element(),
    )
}

#[cfg(test)]
#[path = "desk_keys_tests.rs"]
mod declarative_key_tests;
