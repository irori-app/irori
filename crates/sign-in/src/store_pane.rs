//! Linux store surface for GPUI. GTK owns only an offscreen widget, so the
//! compositor never has to reparent another client's surface. No sign-in
//! capture scripts, page IPC, debugging port or loopback server.
//!
//! stdin: bounded JSON lines. stdout: little-endian u32 width, height, URL
//! byte length, then UTF-8 URL and tightly packed BGRA. One outstanding frame.
//! A 0x0 packet carries just a CSS cursor name and needs no acknowledgement.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::DirBuilderExt as _;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use gtk::{OffscreenWindow, cairo, glib, prelude::*};
use serde_json::Value;
use webkit2gtk::{
    CookieManagerExt as _, CookiePersistentStorage, DownloadExt as _, HardwareAccelerationPolicy,
    LoadEvent, NavigationPolicyDecision, NavigationPolicyDecisionExt as _, PolicyDecisionExt as _,
    SettingsExt as _, URIRequestExt as _, WebContext, WebContextExt as _, WebView, WebViewExt as _,
    WebsiteDataManager,
};

mod input;

#[cfg(test)]
mod smoke_tests;

pub(super) fn main(mut args: impl Iterator<Item = String>) -> u8 {
    let Some(profile) = args.next() else { return 1 };
    if args.next().is_some() || !std::path::Path::new(&profile).is_absolute() {
        return 1;
    }
    u8::from(run(&profile).is_err())
}

fn https(raw: &str) -> bool {
    raw.len() <= 8192
        && url::Url::parse(raw).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
}

fn browser(profile: &str) -> Result<WebView> {
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(profile)?;
    let data = WebsiteDataManager::builder()
        .base_data_directory(profile)
        .base_cache_directory(format!("{profile}/cache"))
        .build();
    // Use the same WebKit profile as the existing Wry store window. Keep
    // using SQLite for users of the first preview who signed in there.
    use webkit2gtk::WebsiteDataManagerExt as _;
    if let Some(cookies) = data.cookie_manager() {
        let sqlite = format!("{profile}/cookies.sqlite");
        if std::path::Path::new(&sqlite).exists() {
            cookies.set_persistent_storage(&sqlite, CookiePersistentStorage::Sqlite);
        } else {
            cookies.set_persistent_storage(
                &format!("{profile}/cookies"),
                CookiePersistentStorage::Text,
            );
        }
    }
    let context = WebContext::with_website_data_manager(&data);
    context.set_sandbox_enabled(true);
    context.connect_download_started(|_, dl| dl.cancel());
    Ok(WebView::with_context(&context))
}

fn configure(view: &WebView) {
    if let Some(settings) = webkit2gtk::WebViewExt::settings(view) {
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
        settings.set_media_playback_requires_user_gesture(true);
        settings.set_enable_fullscreen(false);
    }
    view.connect_context_menu(|_, _, _, _| true);
    view.connect_run_file_chooser(|_, req| {
        use webkit2gtk::FileChooserRequestExt as _;
        req.cancel();
        true
    });
    view.connect_decide_policy(|_, decision, _| {
        if let Some(nav) = decision.dynamic_cast_ref::<NavigationPolicyDecision>() {
            let uri = nav
                .navigation_action()
                .and_then(|a| a.request())
                .and_then(|r| r.uri());
            if !uri.is_some_and(|s| https(&s) || s == "about:blank" || s == "about:srcdoc") {
                decision.ignore();
                return true;
            }
        }
        false
    });
    view.connect_web_process_terminated(|_, _| gtk::main_quit());
}

struct Document {
    view: WebView,
    committed: Rc<RefCell<String>>,
}

impl Document {
    fn new(view: WebView) -> Self {
        configure(&view);
        let committed = Rc::new(RefCell::new(String::new()));
        let target = committed.clone();
        view.connect_load_changed(move |view, event| {
            if event == LoadEvent::Committed {
                *target.borrow_mut() = address(view);
            }
        });
        // Same-document navigations (pushState) do not commit a new page.
        let target = committed.clone();
        view.connect_uri_notify(move |view| {
            if !view.is_loading() {
                *target.borrow_mut() = address(view);
            }
        });
        Self { view, committed }
    }
}

fn address(view: &WebView) -> String {
    view.uri()
        .filter(|s| https(s))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn frame_interval(refresh: Duration, interactive: bool) -> Duration {
    if interactive {
        refresh
    } else {
        refresh.max(Duration::from_millis(50))
    }
}

struct Pane {
    window: OffscreenWindow,
    stack: gtk::Stack,
    main: Document,
    popup: RefCell<Option<Document>>,
    buffer: RefCell<Option<cairo::ImageSurface>>,
    dirty: Cell<bool>,
    waiting: Cell<bool>,
    last_frame: Cell<Option<Instant>>,
    last_input: Cell<Option<Instant>>,
    refresh: Cell<Duration>,
    cursor: Cell<&'static str>,
}

impl Pane {
    fn new(view: WebView) -> Rc<Self> {
        let window = OffscreenWindow::new();
        window.set_default_size(960, 600);
        let stack = gtk::Stack::new();
        stack.add(&view);
        window.add(&stack);
        let pane = Rc::new(Self {
            window,
            stack,
            main: Document::new(view.clone()),
            popup: RefCell::default(),
            buffer: RefCell::default(),
            dirty: Cell::new(false),
            waiting: Cell::new(false),
            last_frame: Cell::new(None),
            last_input: Cell::new(None),
            refresh: Cell::new(Duration::from_micros(16_667)),
            cursor: Cell::new("default"),
        });
        pane.watch_cursor(&view);
        // Keep one user-initiated checkout or identity challenge related to
        // its opener. It occupies the pane until window.close() or Back.
        let weak = Rc::downgrade(&pane);
        view.connect_create(move |opener, action| {
            let pane = weak.upgrade()?;
            if !action.is_user_gesture() || pane.popup.borrow().is_some() {
                return None;
            }
            let popup = WebView::with_related_view(opener);
            let weak = Rc::downgrade(&pane);
            popup.connect_close(move |_| {
                if let Some(pane) = weak.upgrade() {
                    pane.dismiss();
                }
            });
            pane.popup.replace(Some(Document::new(popup.clone())));
            pane.watch_cursor(&popup);
            pane.stack.add(&popup);
            popup.show();
            pane.stack.set_visible_child(&popup);
            pane.set_cursor("default");
            popup.grab_focus();
            Some(popup.upcast())
        });
        pane
    }

    fn dismiss(&self) {
        let popup = self.popup.take();
        if let Some(doc) = popup {
            self.stack.set_visible_child(&self.main.view);
            self.stack.remove(&doc.view);
            self.set_cursor("default");
            self.main.view.grab_focus();
        }
    }

    fn active(&self) -> WebView {
        self.popup
            .borrow()
            .as_ref()
            .unwrap_or(&self.main)
            .view
            .clone()
    }

    fn watch_cursor(self: &Rc<Self>, view: &WebView) {
        let weak = Rc::downgrade(self);
        view.connect_realize(move |view| {
            let Some(window) = view.window() else { return };
            let weak = weak.clone();
            let target = view.downgrade();
            window.connect_cursor_notify(move |window| {
                let (Some(pane), Some(target)) = (weak.upgrade(), target.upgrade()) else {
                    return;
                };
                if pane.active() == target {
                    pane.set_cursor(input::cursor_name(window));
                }
            });
        });
    }

    fn set_cursor(&self, name: &'static str) {
        if self.cursor.replace(name) == name || cfg!(test) {
            return;
        }
        let mut out = std::io::stdout().lock();
        if out
            .write_all(&[0; 8])
            .and_then(|_| out.write_all(&(name.len() as u32).to_le_bytes()))
            .and_then(|_| out.write_all(name.as_bytes()))
            .and_then(|_| out.flush())
            .is_err()
        {
            gtk::main_quit();
        }
    }

    fn frame_delay(&self) -> Duration {
        let interactive = self
            .last_input
            .get()
            .is_some_and(|t| t.elapsed() < Duration::from_millis(300));
        let interval = frame_interval(self.refresh.get(), interactive);
        self.last_frame.get().map_or(Duration::ZERO, |last| {
            interval.saturating_sub(last.elapsed())
        })
    }

    fn damage(self: &Rc<Self>) {
        if self.dirty.replace(true) || self.waiting.get() {
            return;
        }
        // Throttle animated pages, without a timer on static pages.
        let delay = self.frame_delay();
        let pane = self.clone();
        glib::timeout_add_local_once(delay, move || {
            pane.dirty.set(false);
            if pane.send_frame().is_err() {
                gtk::main_quit();
            }
        });
    }

    fn send_frame(&self) -> Result<()> {
        let w = self.window.allocated_width();
        let h = self.window.allocated_height();
        ensure!((1..=1920).contains(&w) && (1..=1200).contains(&h));
        let surface = self.window.surface().context("missing GTK surface")?;
        // GTK already has packed BGRA on common unscaled image surfaces.
        // Keep the scaled copy path for HiDPI and non-image surfaces.
        self.last_frame.set(Some(Instant::now()));
        if let Ok(image) = cairo::ImageSurface::try_from(surface.clone())
            && image.format() == cairo::Format::ARgb32
            && image.width() == w
            && image.height() == h
            && image.stride() == w * 4
            && image.device_scale() == (1., 1.)
        {
            return self.write_store_pixels(&image);
        }
        let mut buffer = self.buffer.borrow_mut();
        if buffer
            .as_ref()
            .is_none_or(|im| im.width() != w || im.height() != h)
        {
            *buffer = Some(cairo::ImageSurface::create(cairo::Format::ARgb32, w, h)?);
        }
        let image = buffer.as_ref().context("missing pixel buffer")?;
        let ctx = cairo::Context::new(image)?;
        ctx.set_operator(cairo::Operator::Source);
        ctx.set_source_surface(&surface, 0., 0.)?;
        ctx.paint()?;
        drop(ctx);
        self.write_store_pixels(image)
    }

    fn write_store_pixels(&self, image: &cairo::ImageSurface) -> Result<()> {
        let w = image.width();
        let h = image.height();
        let popup = self.popup.borrow();
        let url = popup.as_ref().unwrap_or(&self.main).committed.borrow();
        let mut out = std::io::stdout().lock();
        out.write_all(&w.to_le_bytes())?;
        out.write_all(&h.to_le_bytes())?;
        out.write_all(&(url.len() as u32).to_le_bytes())?;
        out.write_all(url.as_bytes())?;
        let mut result = Ok(());
        image.with_data(|pixels| result = out.write_all(pixels))?;
        result?;
        out.flush()?;
        self.waiting.set(true);
        Ok(())
    }

    fn command(self: &Rc<Self>, msg: Value) -> Result<()> {
        let op = msg["op"].as_str();
        if matches!(op, Some("ack" | "size"))
            && let Some(us) = msg["interval_us"].as_u64()
        {
            self.refresh
                .set(Duration::from_micros(us.clamp(1_000, 100_000)));
        }
        if op != Some("ack") {
            self.last_input.set(Some(Instant::now()));
        }
        match op {
            Some("ack") => {
                if self.waiting.replace(false) && self.dirty.replace(false) {
                    self.damage();
                }
            }
            Some("size") => {
                let w = msg["w"].as_i64().context("width")?.clamp(1, 1920);
                let h = msg["h"].as_i64().context("height")?.clamp(1, 1200);
                self.window.set_default_size(w as i32, h as i32);
                self.window.queue_resize();
            }
            Some("load") => {
                let url = msg["url"]
                    .as_str()
                    .filter(|s| https(s))
                    .context("store URL")?;
                self.dismiss();
                self.main.view.load_uri(url);
            }
            Some("back") if !self.active().can_go_back() => self.dismiss(),
            Some("back") => self.active().go_back(),
            Some("forward") => self.active().go_forward(),
            Some("reload") => self.active().reload(),
            _ => input::dispatch(&self.active(), &msg),
        }
        Ok(())
    }
}

fn listen(pane: Rc<Pane>) -> Result<()> {
    let mut pipe = std::fs::File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    let mut line = Vec::new();
    glib::unix_fd_add_local(
        pipe.as_raw_fd(),
        glib::IOCondition::IN | glib::IOCondition::HUP,
        move |_, _| {
            let mut bytes = [0; 4096];
            if let Ok(n @ 1..) = pipe.read(&mut bytes) {
                for b in bytes.into_iter().take(n) {
                    if b == b'\n' {
                        if !serde_json::from_slice(&line).is_ok_and(|m| pane.command(m).is_ok()) {
                            gtk::main_quit();
                            return glib::ControlFlow::Break;
                        }
                        line.clear();
                    } else if line.len() < 16384 {
                        line.push(b);
                    } else {
                        gtk::main_quit();
                        return glib::ControlFlow::Break;
                    }
                }
                return glib::ControlFlow::Continue;
            }
            gtk::main_quit();
            glib::ControlFlow::Break
        },
    );
    Ok(())
}

fn run(profile: &str) -> Result<()> {
    gtk::init()?;
    if let Some(settings) = gtk::Settings::default() {
        // Avoid pushing full frames solely for fading overlay scrollbars.
        if settings.find_property("gtk-overlay-scrolling").is_some() {
            settings.set_property("gtk-overlay-scrolling", false);
        }
    }
    let pane = Pane::new(browser(profile)?);
    let weak = Rc::downgrade(&pane);
    pane.window.connect_damage_event(move |_, _| {
        if let Some(pane) = weak.upgrade() {
            pane.damage();
        }
        false
    });
    pane.window.show_all();
    pane.main.view.grab_focus();
    listen(pane)?;
    gtk::main();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn active_frames_follow_the_display_and_animation_slows_when_idle() {
        for us in [33_333, 16_667, 8_333, 6_944, 4_167] {
            let period = Duration::from_micros(us);
            assert_eq!(frame_interval(period, true), period);
            assert_eq!(frame_interval(period, false), Duration::from_millis(50));
        }
    }
    #[test]
    fn only_https_without_userinfo() {
        assert!(https("https://www.gog.com/"));
        for url in [
            "file:///tmp/test",
            "https://a@b",
            "http://store.invalid",
            "javascript:void(0)",
        ] {
            assert!(!https(url));
        }
    }
}
