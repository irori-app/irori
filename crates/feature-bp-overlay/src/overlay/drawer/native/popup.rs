//! A passive surface positioned independently from the interactive drawer.
//! Closing this window never raises the launcher or takes an input lease.
use super::super::monitor::History;
use super::{Active, Reading};
use crate::overlay::window::{open_overlay_window, passive_window_options};
use anyhow::{Context as _, Result};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, IntoElement, Pixels, Render,
    Window, WindowKind, point, px, size,
};
use irori_settings_schema::settings::{NativeHud, PanelCorner, PanelStyle};
use irori_ui_bigpicture::Colors;

pub(super) struct Panel {
    handle: AnyWindowHandle,
    view: Entity<View>,
    geometry: Bounds<Pixels>,
    corner: PanelCorner,
}
struct View {
    panel: NativeHud,
    reading: Reading,
    history: History,
}
impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(16.));
        self.history.card(
            self.panel,
            &self.reading.system,
            Colors::base(cx).console_panel(cx),
        )
    }
}

fn placement(screen: Bounds<Pixels>, panel: NativeHud) -> Bounds<Pixels> {
    let width = px(if panel.style == PanelStyle::Fps {
        130.
    } else {
        304.
    })
    .min(screen.size.width);
    let height = px(match panel.style {
        PanelStyle::Full => 164.,
        PanelStyle::Compact => 86.,
        PanelStyle::Graph => 112.,
        _ => 56.,
    })
    .min(screen.size.height);
    let right = matches!(
        panel.corner,
        PanelCorner::TopRight | PanelCorner::BottomRight
    );
    let bottom = matches!(
        panel.corner,
        PanelCorner::BottomLeft | PanelCorner::BottomRight
    );
    let offset = |len: Pixels, far: bool| {
        let pad = px(20.).min(len / 2.);
        if far { len - pad } else { pad }
    };
    Bounds::new(
        point(
            screen.origin.x + offset(screen.size.width - width, right),
            screen.origin.y + offset(screen.size.height - height, bottom),
        ),
        size(width, height),
    )
}

pub(super) fn close(cx: &mut App) {
    if let Some(panel) = cx.default_global::<Active>().popup.take()
        && panel
            .handle
            .update(cx, |_, window, _| window.remove_window())
            .is_err()
    {
        tracing::debug!("passive panel already gone");
    }
}

#[cfg(target_os = "linux")]
fn kind(corner: PanelCorner, cx: &App) -> WindowKind {
    use gpui_kit::layer_shell::Anchor;
    if cx.compositor_name() != "Wayland" {
        return WindowKind::PopUp;
    }
    let anchor = match corner {
        PanelCorner::TopLeft => Anchor::TOP | Anchor::LEFT,
        PanelCorner::TopRight => Anchor::TOP | Anchor::RIGHT,
        PanelCorner::BottomLeft => Anchor::BOTTOM | Anchor::LEFT,
        PanelCorner::BottomRight => Anchor::BOTTOM | Anchor::RIGHT,
    };
    crate::overlay::window::wayland_overlay_layer(
        "irori-performance",
        anchor,
        (px(20.), px(20.), px(20.), px(20.)),
    )
}

pub(super) fn sync(
    panel: NativeHud,
    reading: Reading,
    history: History,
    cx: &mut App,
) -> Result<()> {
    #[cfg(windows)]
    let visible =
        reading.foreground && crate::overlay::window::exclusive_fullscreen() == Some(false);
    #[cfg(target_os = "linux")]
    let visible = reading.foreground
        || super::super::is_open(cx)
        || (cx.compositor_name() == "Wayland" && cx.active_window().is_none());
    if !visible {
        close(cx);
        return Ok(());
    }
    #[cfg(windows)]
    let (target, scale, screen, kind) = {
        let target = reading.target.clone().context("no matched monitor")?;
        let (b, s) = target.monitor().context("no game monitor")?;
        (
            target,
            s,
            Bounds::new(
                point(px(b.x as f32 / s), px(b.y as f32 / s)),
                size(px(b.width as f32 / s), px(b.height as f32 / s)),
            ),
            WindowKind::PopUp,
        )
    };
    #[cfg(target_os = "linux")]
    let (screen, kind) = (
        cx.primary_display().context("no display")?.bounds(),
        kind(panel.corner, cx),
    );
    let geometry = placement(screen, panel);
    let next = View {
        panel,
        reading,
        history,
    };
    if let Some(popup) = cx.default_global::<Active>().popup.as_ref()
        && popup.geometry == geometry
        && popup.corner == panel.corner
    {
        let view = popup.view.clone();
        popup.handle.update(cx, |_, _, cx| {
            view.update(cx, |v, cx| {
                *v = next;
                cx.notify();
            })
        })?;
        return Ok(());
    }
    close(cx);
    let options = passive_window_options(kind, geometry);
    let (handle, view) = open_overlay_window(options, cx, |window, cx| {
        window.set_input_region(Some(&[]));
        cx.new(|_| next)
    })?;
    cx.default_global::<Active>().popup = Some(Panel {
        handle,
        view,
        geometry,
        corner: panel.corner,
    });
    #[cfg(target_os = "linux")]
    if cx.compositor_name() != "Wayland" {
        let xid = handle
            .update(cx, |_, window, _| irori_ui::glass::x11_window_id(window))?
            .context("no X11 popup")?;
        let backend = irori_ui::backend(cx);
        let result = backend.spawn_blocking(move || {
            irori_services::game_window::PresentationStream::pass_pointer(xid)
        });
        cx.spawn(async move |cx| {
            if !matches!(result.await, Ok(Ok(()))) {
                cx.update(|cx| {
                    let state = cx.default_global::<Active>();
                    if state.popup.as_ref().is_some_and(|p| p.handle == handle)
                        && let Some((id, start)) = state.route.clone()
                    {
                        super::failure(&id, start, cx);
                    }
                });
            }
        })
        .detach();
    }
    #[cfg(windows)]
    {
        let hwnd = handle
            .update(cx, |_, window, _| super::super::windows::hwnd(window))?
            .context("no HWND")?;
        let rect = irori_services::game_window::WindowRect {
            x: (f32::from(geometry.origin.x) * scale).round() as i32,
            y: (f32::from(geometry.origin.y) * scale).round() as i32,
            width: (f32::from(geometry.size.width) * scale).round() as u32,
            height: (f32::from(geometry.size.height) * scale).round() as u32,
        };
        anyhow::ensure!(
            target.passive_popup(hwnd, rect, &irori_ui::backend(cx)),
            "popup placement failed"
        );
    }
    Ok(())
}

#[test]
fn corners_stay_inside_the_game_display() {
    for (width, height) in [(1280., 800.), (1920., 1080.), (220., 130.)] {
        let screen = Bounds::new(point(px(-width), px(0.)), size(px(width), px(height)));
        for corner in [
            PanelCorner::TopLeft,
            PanelCorner::TopRight,
            PanelCorner::BottomRight,
            PanelCorner::BottomLeft,
        ] {
            let area = placement(
                screen,
                NativeHud {
                    style: PanelStyle::Full,
                    corner,
                    ..Default::default()
                },
            );
            assert!(area.origin.x >= screen.origin.x && area.origin.x + area.size.width <= px(0.));
            assert!(area.origin.y >= px(0.) && area.origin.y + area.size.height <= px(height));
        }
    }
}
