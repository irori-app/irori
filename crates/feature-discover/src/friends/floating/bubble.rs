//! A small non-activating top-level surface. No invisible full-screen
//! overlay, no keyboard grab and no active roster until explicitly opened.
use super::{Desktop, Dock, chat_seen, placement, windows};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    MouseButton, MouseUpEvent, ParentElement as _, Pixels, Point, Render,
    StatefulInteractiveElement as _, Styled as _, Window, WindowKind, div, px, rems,
};
use irori_ui::art::art_store;
use irori_ui::i18n::t;

pub(super) fn open(dock: Dock, cx: &mut App) -> anyhow::Result<AnyWindowHandle> {
    let kind = placement::bubble_kind(dock, cx);
    let layered = !matches!(kind, WindowKind::PopUp);
    let create = |kind, cx: &mut App| {
        cx.open_window(placement::options(kind, dock.bubble(), true), |w, cx| {
            w.set_client_inset(px(0.));
            w.set_window_title(&t("manage.friends.title"));
            cx.new(|cx| {
                let art = art_store(cx);
                cx.observe(&art, |_, _, cx| {
                    if cx.global::<Desktop>().alert.is_some() {
                        cx.notify();
                    }
                })
                .detach();
                Bubble { dock, down: None }
            })
        })
    };
    match create(kind, cx) {
        Ok(handle) => Ok(handle.into()),
        // Compositors without layer-shell still support independent toplevels.
        Err(e) if layered => {
            tracing::info!("using a desktop window for Friends: {e:#}");
            create(WindowKind::Normal, cx).map(Into::into)
        }
        Err(e) => Err(e),
    }
}

struct Bubble {
    dock: Dock,
    down: Option<Point<Pixels>>,
}

impl Bubble {
    fn release(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(start) = self.down.take() else {
            return;
        };
        let delta = event.position - start;
        if delta.x.abs().max(delta.y.abs()) < px(5.) {
            cx.defer(toggle);
            return;
        }
        // Use the actual release even outside the tiny surface. Re-map only
        // once per drag; Wayland layer surfaces are placed by their anchors.
        let (left, y) = self.dock.dropped(self.dock.bubble().center() + delta);
        let b = irori_ui::backend(cx);
        let setter = b.clone();
        drop(b.spawn_blocking(move || {
            setter.settings.update_app(|app| {
                app.ui.friends_bubble_left = left;
                app.ui.friends_bubble_y = y;
            })
        }));
    }
}

fn toggle(cx: &mut App) {
    let show_list = cx.global::<Desktop>().list.is_some();
    let state = cx.global::<Desktop>();
    if let Some(alert) = &state.alert {
        let dest = state
            .detached
            .as_ref()
            .filter(|d| d.friend == alert.friend)
            .map(|d| d.panel.handle)
            .or_else(|| {
                state
                    .list
                    .as_ref()
                    .filter(|p| p.view == alert.target)
                    .map(|p| p.handle)
            })
            .or_else(|| {
                alert
                    .target
                    .upgrade()
                    .filter(|v| v.read(cx).page)
                    .and(state.main)
            });
        if let Some(w) = dest {
            let friend = alert.friend;
            if w.update(cx, |_, w, _| w.activate_window()).is_ok() {
                chat_seen(friend, cx);
                return;
            }
        }
    }
    if show_list {
        windows::park(cx);
    } else {
        windows::open_list(cx);
    }
}

impl Render for Bubble {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = cx.global::<Desktop>();
        let expanded = state.list.is_some();
        let theme = cx.theme();
        let ink = theme.primary;
        let surface = theme.background;
        let edge = theme.border;
        let hover = theme.secondary;
        let count = state.alert.as_ref().map_or(0, |a| a.count);
        let label = if count > 0 {
            t("manage.friends.float.new")
        } else if expanded {
            t("manage.friends.float.collapse")
        } else {
            t("manage.friends.float.open")
        };
        let avatar = state
            .alert
            .as_ref()
            .filter(|_| {
                irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .ui
                    .friends_bubble_avatar
            })
            .map(|a| (a.name.clone(), a.avatar.clone()));
        w.set_rem_size(px(16.) * self.dock.scale);
        let content = if let Some((name, url)) = avatar {
            crate::friends::person::compact_portrait(&name, &url, None, 3., w, cx)
        } else {
            Icon::new(IconName::Users)
                .size(rems(1.65))
                .text_color(ink)
                .into_any_element()
        };
        h_flex()
            .id("friends-bubble")
            .debug_selector(|| "friends-bubble".into())
            .aria_label(label)
            .size_full()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui_kit::MouseDownEvent, _, _| {
                    this.down = Some(e.position)
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .on_key_down(|e, _, cx| {
                if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                    cx.defer(toggle)
                }
            })
            .child(
                h_flex()
                    .relative()
                    .items_center()
                    .justify_center()
                    .size(rems(3.5))
                    .window_surface()
                    .rounded_full()
                    .bg(surface)
                    .hover(move |d| d.bg(hover))
                    .border_1()
                    .border_color(edge)
                    .when(expanded, |d| d.border_2().border_color(ink))
                    .child(content)
                    .when(count > 0, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(rems(-0.22))
                                .right(rems(-0.22))
                                .window_surface()
                                .rounded_full()
                                .border_2()
                                .border_color(surface)
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(ink)
                                .text_color(cx.theme().primary_foreground)
                                .min_w(rems(1.42))
                                .h(rems(1.42))
                                .px_1()
                                .font_bold()
                                .text_size(rems(0.75))
                                .debug_selector(|| "friends-bubble-count".into())
                                .child(count.to_string()),
                        )
                    }),
            )
    }
}
