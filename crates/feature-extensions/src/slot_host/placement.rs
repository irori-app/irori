//! Optional desktop destinations. Only reuse pages the user has already opened.
//! Native routes, the regular library import button and the original dialog remain available.
use super::*;
use gpui_kit::AnyView;
use irori_ui::nav::Route;
const GAME_WIDGETS: usize = 3;

fn route_slot(route: &Route) -> Option<usize> {
    match route {
        Route::Library => Some(4),
        Route::Stats => Some(5),
        Route::Downloads => Some(6),
        _ => None,
    }
}

pub fn page_override<'a>(route: &Route, cx: &'a App) -> Option<&'a str> {
    available(cx)?.ids.get(route_slot(route)?)?.as_deref()
}

pub fn restore_route(route: &Route, cx: &mut App) {
    if let Some(slot) = route_slot(route)
        && let Some(mut p) = available(cx).cloned()
        && p.ids[slot].take().is_some()
    {
        p.confirm = None;
        cx.set_global(p);
        cx.refresh_windows();
    }
}

pub fn game_widgets(cx: &App) -> Option<AnyElement> {
    let pins = available(cx)?;
    let id = pins.ids[GAME_WIDGETS].as_ref()?;
    let sections = cached_or_fetch(UiSlotKind::SidebarPage, None, "", cx)?;
    if !sections.iter().any(|s| s.ext_id == *id) {
        return None;
    }
    Some(
        div()
            .w_full()
            .h(rems(12.))
            .flex_shrink_0()
            .overflow_hidden()
            .child(pins.widget.clone()?)
            .into_any_element(),
    )
}

use gpui_kit::{
    component::{
        Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
    },
    div,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, open_modal_shell};

#[derive(Default, Clone)]
struct Pins {
    ids: [Option<String>; 7],
    widget: Option<AnyView>,
    rev: u64,
    confirm: Option<(usize, String)>,
}
impl Global for Pins {}
fn available(cx: &App) -> Option<&Pins> {
    let pins = cx.try_global::<Pins>()?;
    let host = &backend(cx).ext_host;
    (!irori_ui::models::viewer_mode(cx)
        && !host.is_suppressed()
        && host.host_failure().is_none()
        && host.extension_revision() == pins.rev)
        .then_some(pins)
}

pub(super) fn controls(owner: &str, cx: &App) -> AnyElement {
    if irori_ui::models::viewer_mode(cx) || is_ext_suppressed(cx) {
        return div().into_any_element();
    }
    let saved = available(cx);
    let rev = backend(cx).ext_host.extension_revision();
    let row = |label, slots: std::ops::Range<usize>| {
        let mut row = h_flex()
            .gap_1()
            .items_center()
            .flex_wrap()
            .child(muted_xs(t(label), cx));
        for slot in slots {
            let key = [
                "shell.nav.stats",
                "ui.notify.action_game_page",
                "shell.palette.add_game",
                "ui.studio.widgets",
                "shell.nav.library",
                "shell.nav.stats",
                "shell.nav.downloads",
            ][slot];
            let other = saved.and_then(|s| s.ids[slot].as_deref());
            let selected = other == Some(owner);
            let owner = owner.to_owned();
            let mut label = if slot == 4 {
                t("settings.addons.workshop.replace").to_string()
            } else if slot == GAME_WIDGETS {
                format!("{} · {}", t("ui.notify.action_game_page"), t(key))
            } else {
                t(key).to_string()
            };
            let conflict = other.is_some() && !selected;
            let confirm = saved
                .and_then(|s| s.confirm.as_ref())
                .is_some_and(|(n, id)| *n == slot && *id == owner);
            if let Some(old) = other.filter(|_| conflict) {
                label = if confirm {
                    format!("{} · {old} → {owner} ?", t(key))
                } else {
                    format!("{label} · {old}")
                };
            }
            let previous = other.map(str::to_owned);
            let button = Button::new(("pin-addon", slot)).small().label(label);
            let button = if selected {
                button.primary()
            } else {
                button.outline()
            };
            row = row.child(button.on_click(move |_, w, cx| {
                if backend(cx).ext_host.extension_revision() != rev
                    || is_ext_suppressed(cx)
                    || irori_ui::models::viewer_mode(cx)
                {
                    return;
                }
                let mut pins = available(cx).cloned().unwrap_or(Pins {
                    rev,
                    ..Default::default()
                });
                if pins.ids[slot] != previous {
                    return;
                }
                if conflict
                    && !(confirm
                        && pins
                            .confirm
                            .as_ref()
                            .is_some_and(|(n, id)| *n == slot && *id == owner))
                {
                    pins.confirm = Some((slot, owner.clone()));
                } else {
                    if slot == GAME_WIDGETS {
                        pins.widget = if selected {
                            None
                        } else {
                            let Some(entry) =
                                sidebar_pages(cx).into_iter().find(|e| e.ext_id == owner)
                            else {
                                return;
                            };
                            Some((entry.render_page)(w, cx))
                        };
                    }
                    pins.confirm = None;
                    pins.ids[slot] = (!selected).then(|| owner.clone());
                }
                cx.set_global(pins);
                cx.refresh_windows();
            }));
        }
        row
    };
    gpui_kit::component::v_flex()
        .gap_1()
        .child(row("addons.shelf.pin", 0..3))
        .child(row("settings.addons.studio.replace", 3..7))
        .into_any_element()
}

fn page(slot: usize, cx: &App) -> Option<AddonSidebarEntry> {
    let id = available(cx)?.ids[slot].as_ref()?;
    sidebar_pages(cx).into_iter().find(|p| p.ext_id == *id)
}
type Native = fn(&mut Window, &mut App);
fn present(entry: AddonSidebarEntry, native: Option<Native>, w: &mut Window, cx: &mut App) {
    let body = (entry.render_page)(w, cx);
    open_modal_shell(
        ModalShellSpec {
            title: entry.title,
            width_rems: 43.,
            scroll: Some(("pinned-page".into(), 23.)),
            ..Default::default()
        },
        Rc::new(move |_, _| {
            div()
                .w_full()
                .h(rems(21.))
                .child(body.clone())
                .into_any_element()
        }),
        Some(Rc::new(move |_, _| {
            let mut row = h_flex().gap_2().flex_wrap();
            if let Some(native) = native {
                row = row.child(
                    CapsuleBtn::primary(
                        "native-import",
                        format!("Irori · {}", t("shell.palette.add_game")).into(),
                    )
                    .on_press(move |_, w, cx| {
                        w.close_dialog(cx);
                        w.defer(cx, native);
                    }),
                );
            }
            row.child(
                CapsuleBtn::outline("close-pinned", t("settings.addons.action.close"))
                    .on_press(|_, w, cx| w.close_dialog(cx)),
            )
            .into_any_element()
        })),
        w,
        cx,
    );
}

/// A session-only toolbar entry. The page is not given the current game or route.
pub fn desktop_entry(game: bool, cx: &App) -> Option<AnyElement> {
    let slot = usize::from(game);
    let p = page(slot, cx)?;
    Some(
        h_flex()
            .gap_1()
            .px_2()
            .child(
                Button::new("pinned-addon")
                    .small()
                    .outline()
                    .label(p.title)
                    .on_click(move |_, w, cx| {
                        if let Some(current) = page(slot, cx)
                            && current.ext_id == p.ext_id
                        {
                            present(current, None, w, cx);
                        }
                    }),
            )
            .into_any_element(),
    )
}

/// Only the desktop palette action participates. No response or worker is awaited.
pub fn add_game(native: Native, w: &mut Window, cx: &mut App) {
    if let Some(p) = page(2, cx) {
        present(p, Some(native), w, cx);
    } else {
        native(w, cx);
    }
}

#[test]
fn only_recoverable_destinations_are_replaceable() {
    assert_eq!(route_slot(&Route::Library), Some(4));
    assert_eq!(route_slot(&Route::Stats), Some(5));
    assert_eq!(route_slot(&Route::Downloads), Some(6));
    assert_eq!(route_slot(&Route::Stores), None);
}
