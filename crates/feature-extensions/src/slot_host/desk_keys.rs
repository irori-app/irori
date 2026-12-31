//! Restore desktop shortcuts only for installed, unchanged grants. Session overrides stay local.
use super::*;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    switch::Switch,
};
use irori_extensions::shortcuts::{Binding, Slots};
use irori_ui::components::CAPSULE_RADIUS;

#[derive(Default, Clone)]
struct Choices {
    keys: [Option<SidebarCommand>; 3],
    saved: Slots,
    pending: Option<(usize, SidebarCommand)>,
    busy: bool,
    home: Option<(String, u64)>,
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

pub fn library_page(cx: &App) -> Option<&str> {
    let (id, revision) = cx.try_global::<Choices>()?.home.as_ref()?;
    if is_ext_suppressed(cx) || irori_ui::models::viewer_mode(cx) {
        return None;
    }
    let b = backend(cx);
    (*revision == b.ext_host.extension_revision() && b.ext_host.host_failure().is_none())
        .then_some(id.as_str())
}

pub fn restore_library(cx: &mut App) {
    if cx.try_global::<Choices>().is_some_and(|p| p.home.is_some()) {
        change(cx, |prefs| prefs.home = None);
    }
}

pub(super) fn replace_control(id: String, cx: &App) -> AnyElement {
    if irori_ui::models::viewer_mode(cx) {
        return gpui_kit::div().into_any_element();
    }
    let active = library_page(cx) == Some(&id);
    let revision = backend(cx).ext_host.extension_revision();
    h_flex()
        .gap_2()
        .child(
            Switch::new("use-library-page")
                .checked(active)
                .on_click(move |checked, _, cx| {
                    change(cx, |prefs| {
                        prefs.home = checked.then(|| (id.clone(), revision))
                    });
                }),
        )
        .child(muted_xs(t("addons.compose.replace"), cx))
        .into_any_element()
}
