//! User choices are session local. A new extension revision disarms old commands.
use super::*;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    switch::Switch,
};
use irori_ui::components::CAPSULE_RADIUS;

#[derive(Default, Clone)]
struct Choices {
    keys: [Option<SidebarCommand>; 3],
    home: Option<(String, u64)>,
}
impl Global for Choices {}

fn change(cx: &mut App, mutate: impl FnOnce(&mut Choices)) {
    let mut choices = cx.try_global::<Choices>().cloned().unwrap_or_default();
    mutate(&mut choices);
    cx.set_global(choices);
    cx.refresh_windows();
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

pub(crate) fn buttons(command: &SidebarCommand, cx: &App) -> AnyElement {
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
            let button = Button::new(ElementId::Name(
                format!("bind-{}-{}-{slot}", cmd.ext, cmd.id).into(),
            ))
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(format!("{modifier}{}", ["J", "K", "L"][slot]));
            let button = if selected {
                button.outline()
            } else {
                button.ghost()
            };
            button.on_click(move |_, _, cx| {
                change(cx, |prefs| {
                    for choice in &mut prefs.keys {
                        if choice.as_ref() == Some(&cmd) {
                            *choice = None;
                        }
                    }
                    if !selected {
                        prefs.keys[slot] = Some(cmd.clone());
                    }
                })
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
