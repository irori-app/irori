//! GPUI's X11 display is an X screen spanning all RandR monitors. Follow
//! changes on the root and move our override-redirect popup without mapping,
//! raising or focusing any window.

use std::os::fd::AsFd as _;

use anyhow::{Context as _, Result, ensure};
use async_io::Async;
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::randr::{ConnectionExt as _, NotifyMask};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt as _, EventMask,
    MapState,
};
use x11rb::rust_connection::RustConnection;

use super::*;

struct Monitor {
    conn: RustConnection,
    root: u32,
    popup: u32,
    clients: u32,
    active: u32,
    pid: u32,
}

impl Monitor {
    fn connect(popup: u32) -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .context("missing X screen")?
            .root;
        let version = conn.randr_query_version(1, 5)?.reply()?;
        ensure!(
            (version.major_version, version.minor_version) >= (1, 5),
            "no RandR monitors"
        );
        conn.randr_select_input(
            root,
            NotifyMask::SCREEN_CHANGE
                | NotifyMask::CRTC_CHANGE
                | NotifyMask::OUTPUT_CHANGE
                | NotifyMask::RESOURCE_CHANGE,
        )?
        .check()?;
        conn.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new()
                .event_mask(EventMask::SUBSTRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE),
        )?
        .check()?;
        let clients = conn.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom;
        let active = conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")?
            .reply()?
            .atom;
        let pid = conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
        Ok(Self {
            clients,
            active,
            pid,
            conn,
            root,
            popup,
        })
    }

    fn property(&self, window: u32, atom: u32, kind: AtomEnum) -> Option<u32> {
        let reply = self
            .conn
            .get_property(false, window, atom, kind, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        reply.value32()?.next()
    }

    fn bounds(&self, window: u32) -> Option<WindowRect> {
        let size = self.conn.get_geometry(window).ok()?.reply().ok()?;
        // Reparenting WMs report client geometry relative to a frame.
        let pos = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        pos.same_screen.then_some(WindowRect {
            x: pos.dst_x.into(),
            y: pos.dst_y.into(),
            width: size.width.into(),
            height: size.height.into(),
        })
    }

    fn game_client(&self, pids: &HashSet<u32>) -> Option<(u32, WindowRect)> {
        let active = self.property(self.root, self.active, AtomEnum::WINDOW);
        let list = self
            .conn
            .get_property(false, self.root, self.clients, AtomEnum::WINDOW, 0, 4096)
            .ok()?
            .reply()
            .ok()?;
        let mut windows: Vec<_> = list.value32().map(Iterator::collect).unwrap_or_default();
        if windows.is_empty() {
            windows = self.conn.query_tree(self.root).ok()?.reply().ok()?.children;
        }
        let mut candidates = windows.into_iter().filter_map(|win| {
            if win == self.popup
                || !pids.contains(&self.property(win, self.pid, AtomEnum::CARDINAL)?)
            {
                return None;
            }
            let attr = self.conn.get_window_attributes(win).ok()?.reply().ok()?;
            if attr.map_state != MapState::VIEWABLE {
                return None;
            }
            let bounds = self.bounds(win)?;
            (bounds.width > 0 && bounds.height > 0).then_some((win, bounds))
        });
        let first = candidates.next()?;
        if active == Some(first.0) {
            return Some(first);
        }
        let Some(second) = candidates.next() else {
            return Some(first);
        };
        std::iter::once(second)
            .chain(candidates)
            .find(|(id, _)| Some(*id) == active)
    }

    fn place(
        &self,
        pids: &HashSet<u32>,
        place: impl Fn(WindowRect) -> WindowRect,
    ) -> Result<WindowRect> {
        let monitors = self
            .conn
            .randr_get_monitors(self.root, true)?
            .reply()?
            .monitors;
        let outputs: Vec<_> = monitors
            .iter()
            .map(|m| WindowRect {
                x: m.x.into(),
                y: m.y.into(),
                width: m.width.into(),
                height: m.height.into(),
            })
            .collect();
        let primary = monitors.iter().position(|m| m.primary);
        let game = (outputs.len() > 1 && !pids.is_empty())
            .then(|| self.game_client(pids).map(|(_, bounds)| bounds))
            .flatten();
        let surface = self.bounds(self.popup).context("drawer gone")?;
        let output = target(&outputs, game, surface, primary).context("no active output")?;
        let bounds = place(output);
        if surface != bounds {
            // A close may race this worker. Do not configure stale foreign
            // XIDs, or the game client used only for the geometry query.
            ensure!(
                self.property(self.popup, self.pid, AtomEnum::CARDINAL) == Some(std::process::id())
                    && self
                        .conn
                        .get_window_attributes(self.popup)?
                        .reply()?
                        .override_redirect,
                "drawer replaced"
            );
            self.conn
                .configure_window(
                    self.popup,
                    &ConfigureWindowAux::new()
                        .x(bounds.x)
                        .y(bounds.y)
                        .width(bounds.width)
                        .height(bounds.height),
                )?
                .check()?;
        }
        Ok(output)
    }

    async fn changed(&self) -> Result<()> {
        let ready = Async::new_nonblocking(self.conn.stream().as_fd().try_clone_to_owned()?)?;
        loop {
            let mut changed = false;
            while let Some(event) = self.conn.poll_for_event()? {
                changed |= match event {
                    Event::RandrNotify(_) | Event::RandrScreenChangeNotify(_) => true,
                    Event::ConfigureNotify(e) => e.window != self.popup,
                    Event::MapNotify(_) | Event::UnmapNotify(_) | Event::DestroyNotify(_) => true,
                    Event::PropertyNotify(e) => e.atom == self.active || e.atom == self.clients,
                    _ => false,
                };
            }
            if changed {
                return Ok(());
            }
            ready.readable().await?;
        }
    }
}

fn target(
    outputs: &[WindowRect],
    game: Option<WindowRect>,
    surface: WindowRect,
    primary: Option<usize>,
) -> Option<WindowRect> {
    game.and_then(|rect| rect.output(outputs))
        .or_else(|| surface.output(outputs))
        .or(primary)
        .and_then(|i| outputs.get(i))
        .or_else(|| outputs.first())
        .copied()
}

/// Follow only while the overlay is open. All coordinates here, including
/// the supplied popup layout function, are X11 root device pixels. Keep
/// geometry and layout changes on the same worker so an in-flight X11
/// placement can never overwrite a newer one for this popup.
pub async fn watch_x11_popup<Layout: Copy + Send + Sync + 'static>(
    source: impl GameWindowSource + Send + 'static,
    game: GameId,
    popup: u32,
    mut layout: watch::Receiver<Layout>,
    place: impl Fn(WindowRect, Layout) -> WindowRect + Send + 'static,
    changes: watch::Sender<Option<WindowRect>>,
) -> Result<()> {
    // RandR still knows the drawer's output when a launcher exposes no PID.
    let (mut monitor, mut pids) = task::spawn_blocking(move || {
        let pids = source
            .window_process(&game)
            .as_ref()
            .map(platform::game_pids)
            .unwrap_or_default();
        Monitor::connect(popup).map(|monitor| (monitor, pids))
    })
    .await??;
    let mut place = place;
    loop {
        // Mark only the layout about to be applied as seen. A change
        // during the blocking request must still wake the next iteration.
        let requested = *layout.borrow_and_update();
        let output;
        (monitor, pids, place, output) = task::spawn_blocking(move || {
            let result = monitor.place(&pids, |output| place(output, requested));
            (monitor, pids, place, result)
        })
        .await?;
        let next = Some(output?);
        changes.send_if_modified(|old| std::mem::replace(old, next) != next);
        tokio::select! {
            () = changes.closed() => return Ok(()),
            result = layout.changed() => {
                if result.is_err() {
                    return Ok(());
                }
                continue;
            }
            result = monitor.changed() => result?,
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_game_then_surface_then_primary_on_move_and_disconnect() {
        let main = WindowRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let second = WindowRect {
            x: 1920,
            y: 360,
            width: 1280,
            height: 720,
        };
        let outputs = [second, main];
        assert_eq!(target(&outputs, Some(second), main, Some(1)), Some(second));
        assert_eq!(target(&outputs, Some(main), second, Some(1)), Some(main));
        assert_eq!(target(&outputs, None, second, Some(1)), Some(second));
        assert_eq!(target(&[main], Some(second), second, Some(0)), Some(main));
        assert_eq!(target(&[], None, second, None), None);
    }
}

/// Optional Present events for the tracked game only. Dropping the connection
/// also drops the subscription. Never infer frames from the monitor refresh rate.
pub struct PresentationStream {
    active: u32,
    root: u32,
    conn: RustConnection,
    window: u32,
    previous: Option<u64>,
}

impl PresentationStream {
    pub fn open(source: &impl GameWindowSource, game: &GameId) -> Option<Self> {
        let pids = platform::game_pids(&source.window_process(game)?);
        if pids.is_empty() {
            return None;
        }
        let monitor = Monitor::connect(0).ok()?;
        let (window, _) = monitor.game_client(&pids)?;
        let conn = monitor.conn;
        use x11rb::protocol::present::{ConnectionExt as _, EventMask as PresentMask};
        conn.present_query_version(1, 0).ok()?.reply().ok()?;
        conn.present_select_input(
            conn.generate_id().ok()?,
            window,
            PresentMask::COMPLETE_NOTIFY,
        )
        .ok()?
        .check()
        .ok()?;
        Some(Self {
            conn,
            window,
            previous: None,
            active: monitor.active,
            root: monitor.root,
        })
    }

    /// Drain a bounded batch from the worker thread. Ignore skipped requests
    /// and timing-only notifications, which do not correspond to a displayed frame.
    pub fn drain_ms(&mut self) -> Result<Vec<f32>> {
        use x11rb::protocol::present::{CompleteKind, CompleteMode};
        let mut times = Vec::new();
        for _ in 0..4096 {
            let Some(event) = self.conn.poll_for_event()? else {
                break;
            };
            if let Event::PresentCompleteNotify(frame) = event
                && frame.window == self.window
                && frame.kind == CompleteKind::PIXMAP
                && frame.mode != CompleteMode::SKIP
                && let Some(prev) = self.previous.replace(frame.ust)
                && let Some(delta) = frame
                    .ust
                    .checked_sub(prev)
                    .filter(|n| (51..5_000_000).contains(n))
            {
                times.push(delta as f32 / 1000.);
            }
        }
        if times.is_empty() {
            self.previous = None
        }
        Ok(times)
    }
}

impl PresentationStream {
    /// Read on the same worker connection as Present. Bare X servers may lack EWMH.
    pub fn foreground(&self) -> Option<bool> {
        let active = self
            .conn
            .get_property(false, self.root, self.active, AtomEnum::WINDOW, 0, 1)
            .ok()?
            .reply()
            .ok()?
            .value32()
            .and_then(|mut values| values.next())
            .or_else(|| Some(self.conn.get_input_focus().ok()?.reply().ok()?.focus))?;
        Some(active == self.window)
    }
    /// Remove the entire mouse input region of our passive popup.
    pub fn pass_pointer(popup: u32) -> Result<()> {
        use x11rb::protocol::{
            shape::{ConnectionExt as _, SK, SO},
            xproto::ClipOrdering,
        };
        let (conn, _) = x11rb::connect(None)?;
        conn.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, popup, 0, 0, &[])?
            .check()?;
        Ok(())
    }
}
