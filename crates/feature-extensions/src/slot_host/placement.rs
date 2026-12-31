//! Optional desktop destinations. Only reuse pages the user has already opened.
//! Native routes, the regular library import button and the original dialog remain available.
use super::*;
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
    ids: [Option<String>; 3],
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
    let mut row = h_flex()
        .gap_1()
        .items_center()
        .flex_wrap()
        .child(muted_xs(t("addons.shelf.pin"), cx));
    for (slot, key) in [
        "shell.nav.stats",
        "ui.notify.action_game_page",
        "shell.palette.add_game",
    ]
    .into_iter()
    .enumerate()
    {
        let other = saved.and_then(|s| s.ids[slot].as_deref());
        let selected = other == Some(owner);
        let owner = owner.to_owned();
        let mut label = t(key).to_string();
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
        let button = Button::new(key).small().label(label);
        let button = if selected {
            button.primary()
        } else {
            button.outline()
        };
        row = row.child(button.on_click(move |_, _, cx| {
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
            if conflict && !confirm {
                pins.confirm = Some((slot, owner.clone()));
            } else {
                pins.confirm = None;
                pins.ids[slot] = (!selected).then(|| owner.clone());
            }
            cx.set_global(pins);
            cx.refresh_windows();
        }));
    }
    row.into_any_element()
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
