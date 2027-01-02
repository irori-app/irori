//! Linux transport. Keep WebKitGTK in the existing optional helper. A slow
//! consumer can hold at most one pending frame, never a queue of screenshots.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    AnyElement, App, Bounds, Context, CursorStyle, FocusHandle, InteractiveElement as _,
    IntoElement as _, Keystroke, Modifiers, MouseButton, ObjectFit, ParentElement as _, Pixels,
    Point, RenderImage, ScrollDelta, Styled as _, StyledImage as _, Subscription, Task, Window,
    div, img,
};
use irori_ui::sign_in_helper::helper;
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc;

use super::{Action, Page, StorePane, secure};

struct Frame {
    image: Arc<RenderImage>,
    size: (u32, u32),
    url: Option<url::Url>,
}

enum Update {
    Pixels(Frame),
    Cursor(CursorStyle),
}

fn cursor(name: &[u8]) -> CursorStyle {
    use CursorStyle as C;
    match name {
        b"pointer" => C::PointingHand,
        b"text" => C::IBeam,
        b"vertical-text" => C::IBeamCursorForVerticalLayout,
        b"grab" => C::OpenHand,
        b"grabbing" => C::ClosedHand,
        b"crosshair" => C::Crosshair,
        b"not-allowed" | b"no-drop" => C::OperationNotAllowed,
        b"copy" => C::DragCopy,
        b"alias" => C::DragLink,
        b"context-menu" => C::ContextualMenu,
        b"ew-resize" | b"e-resize" | b"w-resize" => C::ResizeLeftRight,
        b"ns-resize" | b"n-resize" | b"s-resize" => C::ResizeUpDown,
        b"nwse-resize" | b"se-resize" | b"nw-resize" => C::ResizeUpRightDownLeft,
        b"nesw-resize" | b"ne-resize" | b"sw-resize" => C::ResizeUpLeftDownRight,
        b"col-resize" => C::ResizeColumn,
        b"row-resize" => C::ResizeRow,
        _ => C::Arrow,
    }
}

async fn read_update(input: &mut (impl AsyncRead + Unpin)) -> Result<Update> {
    let w = input.read_u32_le().await?;
    let h = input.read_u32_le().await?;
    let len = input.read_u32_le().await?;
    if w == 0 && h == 0 {
        ensure!((1..=32).contains(&len), "invalid cursor length");
        let mut name = vec![0; len as usize];
        input.read_exact(&mut name).await?;
        return Ok(Update::Cursor(cursor(&name)));
    }
    ensure!(
        (1..=1920).contains(&w) && (1..=1200).contains(&h) && len <= 8192,
        "invalid store frame"
    );
    let mut address = vec![0; len as usize];
    input.read_exact(&mut address).await?;
    let url = secure(std::str::from_utf8(&address)?);
    let mut pixels = vec![0; (w * h * 4) as usize];
    input.read_exact(&mut pixels).await?;
    let buffer = image::RgbaImage::from_raw(w, h, pixels).context("store pixels")?;
    Ok(Update::Pixels(Frame {
        image: Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])),
        size: (w, h),
        url,
    }))
}

async fn stream(
    profile: String,
    initial: String,
    mut commands: mpsc::Receiver<Value>,
    frames: mpsc::Sender<Update>,
) -> Result<()> {
    let mut child = helper()
        .context("missing store helper")?
        .spawn(["--store-pane", &profile], true)?;
    let mut input = child.stdout.take().context("missing output pipe")?;
    let mut output = child.stdin.take().context("missing input pipe")?;
    let mut diagnostics = child.stderr.take().context("missing error pipe")?;
    let read = async {
        let first =
            tokio::time::timeout(Duration::from_secs(15), read_update(&mut input)).await??;
        frames
            .send(first)
            .await
            .map_err(|_| anyhow::anyhow!("store closed"))?;
        loop {
            let frame = read_update(&mut input).await?;
            if frames.send(frame).await.is_err() {
                return Ok(());
            }
        }
    };
    let write = async {
        let mut next = Some(json!({"op":"load","url":initial}));
        while let Some(message) = next {
            let mut line = serde_json::to_vec(&message)?;
            line.push(b'\n');
            output.write_all(&line).await?;
            next = commands.recv().await;
        }
        Ok(())
    };
    // Never log a store's stderr, which can include navigation details.
    let drain = async {
        tokio::io::copy(&mut diagnostics, &mut tokio::io::sink()).await?;
        Ok(())
    };
    tokio::select! { result=read=>result, result=write=>result, result=drain=>result }
}

#[derive(Clone)]
struct Input {
    commands: mpsc::Sender<Value>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    pressed: Rc<Cell<bool>>,
    displayed: Rc<Cell<(u32, u32)>>,
}

fn viewport(w: f32, h: f32) -> (u32, u32) {
    let scale = (1920. / w).min(1200. / h).min(1.);
    (
        (w * scale).round().max(1.) as u32,
        (h * scale).round().max(1.) as u32,
    )
}

// GPUI Linux already represents one wheel detent as three lines.
// WebKit expects smooth GDK wheel units, independent of the UI font.
fn wheel(delta: ScrollDelta) -> (f32, f32) {
    match delta {
        ScrollDelta::Lines(d) => (-d.x / 3., -d.y / 3.),
        ScrollDelta::Pixels(d) => (-f32::from(d.x) / 64., -f32::from(d.y) / 64.),
    }
}

fn display_interval(window: &Window, cx: &App) -> u64 {
    window
        .refresh_interval(cx)
        .map_or(16_667, |d| d.as_micros().clamp(1_000, 100_000) as u64)
}

fn state(m: Modifiers) -> u32 {
    u32::from(m.shift) | (u32::from(m.control) << 2) | (u32::from(m.alt) << 3)
}

impl Input {
    fn send(&self, msg: Value) -> bool {
        self.commands.try_send(msg).is_ok()
    }

    fn pointer(&self, op: &str, p: Point<Pixels>, m: Modifiers, delta: (f32, f32)) {
        let b = self.bounds.get();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        if w <= 0. || h <= 0. {
            return;
        }
        let (vw, vh) = self.displayed.get();
        if (vw, vh) != viewport(w, h) && op != "up" {
            return;
        }
        let x = f32::from(p.x - b.origin.x) * vw as f32 / w;
        let y = f32::from(p.y - b.origin.y) * vh as f32 / h;
        let mask = state(m) | (u32::from(self.pressed.get()) << 8);
        if op == "up" && !self.pressed.replace(false) {
            return;
        }
        if op == "down" {
            self.pressed.set(true);
        }
        if op == "move" && self.commands.capacity() < 8 {
            return;
        }
        self.send(json!({"op":op,"x":x,"y":y,"state":mask,"dx":delta.0,"dy":delta.1}));
    }

    fn key(&self, op: &str, k: &Keystroke) {
        let key = k
            .key_char
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&k.key);
        self.send(json!({"op":op,"key":key,"state":state(k.modifiers)}));
    }
}

pub(super) struct Engine {
    input: Input,
    focus: FocusHandle,
    frame: Option<Frame>,
    cursor: CursorStyle,
    _reader: Task<()>,
    _keys: Subscription,
}

impl Engine {
    pub(super) fn new(
        page: &Page,
        profile: PathBuf,
        window: &mut Window,
        cx: &mut Context<StorePane>,
    ) -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let profile = profile.to_string_lossy().into_owned();
        let (commands, rx) = mpsc::channel(64);
        let (frames, received) = mpsc::channel(1);
        let task =
            irori_ui::run(cx, stream(profile, page.initial.clone(), rx, frames)).abort_on_drop();
        Some(Self::attach(commands, received, task, window, cx))
    }

    fn attach(
        commands: mpsc::Sender<Value>,
        mut received: mpsc::Receiver<Update>,
        task: irori_ui::state::AbortOnDrop<Result<()>>,
        window: &Window,
        cx: &mut Context<StorePane>,
    ) -> Self {
        let reader = cx.spawn_in(window, async move |this, cx| {
            let _task = task;
            while let Some(update) = received.recv().await {
                if this
                    .update_in(cx, |this, window, cx| {
                        let Some(engine) = &mut this.engine else {
                            return;
                        };
                        let frame = match update {
                            Update::Cursor(style) => {
                                engine.cursor = style;
                                cx.notify();
                                return;
                            }
                            Update::Pixels(frame) => frame,
                        };
                        engine.input.displayed.set(frame.size);
                        this.current = frame.url.clone();
                        if let Some(old) = engine.frame.replace(frame) {
                            cx.drop_image(old.image, Some(window));
                        }
                        // Refresh on each ack so moving between displays needs
                        // no separate observer, polling or continuous redraw.
                        let interval = display_interval(window, cx);
                        if !engine
                            .input
                            .send(json!({"op":"ack", "interval_us":interval}))
                        {
                            this.fail(window, cx);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            drop(this.update_in(cx, |this, w, cx| this.fail(w, cx)));
        });
        let focus = cx.focus_handle();
        let target = focus.clone();
        let input = Input {
            commands,
            bounds: Rc::default(),
            pressed: Rc::default(),
            displayed: Rc::default(),
        };
        let press = input.clone();
        let keys = cx.intercept_keystrokes(move |e, w, cx| {
            // Reserve key bindings for the page only while it owns focus.
            if target.is_focused(w) {
                if e.keystroke.key == "f6" {
                    w.focus_next(cx);
                } else {
                    press.key("key", &e.keystroke);
                }
                cx.stop_propagation();
            }
        });
        Self {
            input,
            focus,
            _keys: keys,
            frame: None,
            cursor: CursorStyle::Arrow,
            _reader: reader,
        }
    }

    pub(super) fn close(self, window: &mut Window, cx: &mut App) {
        if let Some(frame) = self.frame {
            cx.drop_image(frame.image, Some(window));
        }
    }

    pub(super) fn navigate(&self, action: Action, home: &str) -> bool {
        self.input.send(match action {
            Action::Home => json!({"op":"load","url":home}),
            Action::Back => json!({"op":"back"}),
            Action::Forward => json!({"op":"forward"}),
            Action::Reload => json!({"op":"reload"}),
        })
    }

    pub(super) fn render(&self, _: &mut Window, _: &mut Context<StorePane>) -> AnyElement {
        let bounds = self.input.clone();
        let down = self.input.clone();
        let up = self.input.clone();
        let outside = self.input.clone();
        let hover = self.input.clone();
        let scroll = self.input.clone();
        let release = self.input.clone();
        let focus = self.focus.clone();
        let content = div().size_full().children(
            self.frame
                .as_ref()
                .map(|f| img(f.image.clone()).size_full().object_fit(ObjectFit::Fill)),
        );
        div()
            .on_children_prepainted(move |children, window, cx| {
                if let Some(&b) = children.first() {
                    let old = bounds.bounds.replace(b);
                    if old.size != b.size {
                        let (w, h) = viewport(b.size.width.into(), b.size.height.into());
                        bounds.send(json!({"op":"size","w":w,"h":h,"interval_us":display_interval(window,cx)}));
                    }
                }
            })
            .size_full()
            .id("store-surface")
            .debug_selector(|| "store-surface".into())
            .cursor(self.cursor)
            .track_focus(&self.focus)
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                focus.focus(w, cx);
                down.pointer("down", e.position, e.modifiers, (0., 0.));
                cx.stop_propagation();
            })
            .on_mouse_up(MouseButton::Left, move |e, _, _| {
                up.pointer("up", e.position, e.modifiers, (0., 0.))
            })
            .on_mouse_up_out(MouseButton::Left, move |e, _, _| {
                outside.pointer("up", e.position, e.modifiers, (0., 0.))
            })
            .on_mouse_move(move |e, _, _| hover.pointer("move", e.position, e.modifiers, (0., 0.)))
            .on_scroll_wheel(move |e, _, cx| {
                scroll.pointer("scroll", e.position, e.modifiers, wheel(e.delta));
                cx.stop_propagation();
            })
            .on_key_up(move |e, _, cx| {
                release.key("release", &e.keystroke);
                cx.stop_propagation();
            })
            .child(content)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wheel_preserves_fractional_motion_and_scroll_direction() {
        use gpui_kit::{point, px};
        assert_eq!(wheel(ScrollDelta::Lines(point(-1.5, 3.))), (0.5, -1.));
        assert_eq!(
            wheel(ScrollDelta::Pixels(point(px(8.), px(-32.)))),
            (-0.125, 0.5)
        );
    }
    #[test]
    fn scale_preserves_aspect_and_bounds() {
        assert_eq!(viewport(1280., 720.), (1280, 720));
        assert_eq!(viewport(3840., 2160.), (1920, 1080));
        assert_eq!(viewport(900., 1800.), (600, 1200));
    }
    #[test]
    fn cursor_only_update_does_not_consume_the_next_frame() {
        let mut bytes = vec![0u8; 8];
        bytes.extend(7u32.to_le_bytes());
        bytes.extend(b"pointer");
        bytes.extend([0; 12]);
        let mut input = bytes.as_slice();
        assert!(matches!(
            futures::executor::block_on(read_update(&mut input)),
            Ok(Update::Cursor(CursorStyle::PointingHand))
        ));
        assert_eq!(input.len(), 12);
    }

    #[test]
    fn bounded_frames_reject_oversize_and_truncation() {
        let mut data = Vec::new();
        for n in [2u32, 1, 0] {
            data.extend(n.to_le_bytes());
        }
        assert!(futures::executor::block_on(read_update(&mut data.as_slice())).is_err());
        data.extend([0; 8]);
        assert!(matches!(
            futures::executor::block_on(read_update(&mut data.as_slice())),
            Ok(Update::Pixels(Frame { size: (2, 1), .. }))
        ));
        for n in [0u32, 1921, u32::MAX] {
            data[..4].copy_from_slice(&n.to_le_bytes());
            assert!(futures::executor::block_on(read_update(&mut data.as_slice())).is_err());
        }
    }

    #[gpui_kit::test]
    fn gpui_displays_a_frame_and_forwards_input_only_when_focused(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{AppContext as _, VisualTestContext, WindowOptions};
        crate::ui_tests::setup(cx);
        let (commands, mut rx) = mpsc::channel(64);
        let (frames, received) = mpsc::channel(1);
        let (handle, pane) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    let page = Page {
                        runner: irori_core::Runner::Gog,
                        home: "https://www.gog.com/",
                        initial: "https://www.gog.com/".into(),
                        from_game: false,
                    };
                    let mut pane = StorePane::new(page, window, cx);
                    let task = irori_ui::BackendTask::ready(Ok(())).abort_on_drop();
                    pane.engine = Some(Engine::attach(commands, received, task, window, cx));
                    pane
                })
            })
            .unwrap()
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.run_until_parked();
        let bounds = vcx.debug_bounds("store-surface").unwrap();
        let size = viewport(bounds.size.width.into(), bounds.size.height.into());
        assert_eq!(rx.try_recv().unwrap()["op"], "size");
        let buffer = image::RgbaImage::new(size.0, size.1);
        frames
            .try_send(Update::Pixels(Frame {
                image: Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])),
                size,
                url: secure("https://www.gog.com/en/game/test?token=private#fragment"),
            }))
            .unwrap();
        vcx.run_until_parked();
        let ack = rx.try_recv().unwrap();
        assert_eq!(ack["op"], "ack");
        assert!(ack["interval_us"].as_u64().unwrap() > 0);
        vcx.update(|_, cx| {
            assert_eq!(pane.read(cx).external(), "https://www.gog.com/en/game/test")
        });
        for style in [
            CursorStyle::PointingHand,
            CursorStyle::IBeam,
            CursorStyle::Arrow,
        ] {
            frames.try_send(Update::Cursor(style)).unwrap();
            vcx.run_until_parked();
            vcx.update(|_, cx| {
                let engine = pane.read(cx).engine.as_ref().unwrap();
                assert_eq!(engine.cursor, style);
                assert!(engine.frame.is_some());
            });
            assert!(rx.try_recv().is_err(), "cursor must not ack a frame");
        }
        vcx.simulate_keystrokes("a");
        assert!(rx.try_recv().is_err());
        vcx.simulate_event(gpui_kit::ScrollWheelEvent {
            position: bounds.center(),
            delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., -3.)),
            modifiers: Modifiers::none(),
            touch_phase: gpui_kit::TouchPhase::Moved,
        });
        let scroll = rx.try_recv().unwrap();
        assert_eq!(scroll["op"], "scroll");
        assert_eq!(scroll["dy"], 1.0, "one wheel detent");
        vcx.simulate_click(bounds.center(), Modifiers::none());
        vcx.simulate_keystrokes("b");
        let events = std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>();
        assert!(events.iter().any(|e| e["op"] == "down"));
        assert!(events.iter().any(|e| e["op"] == "up"));
        assert!(events.iter().any(|e| e["op"] == "key" && e["key"] == "b"));
        drop(frames);
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("store-surface").is_none());
    }
}
