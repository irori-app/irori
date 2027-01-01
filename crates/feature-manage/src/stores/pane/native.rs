//! Native child surfaces on WebView2 and WKWebView. The GPUI canvas supplies
//! the actual content rectangle, including sidebar and interface scale changes.
use super::{Action, Page, StorePane, secure};
use gpui_kit::{AnyElement, App, Context, IntoElement as _, Styled as _, Task, Window, canvas};
use std::path::PathBuf;
use std::rc::Rc;
use wry::{
    WebView, WebViewBuilder,
    dpi::{LogicalPosition, LogicalSize},
};

pub(super) struct Engine {
    view: Rc<WebView>,
    _loads: Task<()>,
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
        let mut context = wry::WebContext::new(Some(profile.clone()));
        let (notify, mut loads) = tokio::sync::mpsc::channel(1);
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_visible(false)
            .with_devtools(false)
            .with_url(&page.initial)
            .with_navigation_handler(|s| secure(&s).is_some())
            .with_new_window_req_handler(|url, _| {
                if secure(&url).is_some() {
                    wry::NewWindowResponse::Allow
                } else {
                    wry::NewWindowResponse::Deny
                }
            })
            .with_download_started_handler(|_, _| false)
            .with_on_page_load_handler(move |_, _| {
                drop(notify.try_send(()));
            });
        #[cfg(target_os = "macos")]
        let builder = {
            use wry::WebViewBuilderExtDarwin as _;
            if objc2::available!(macos = 14.0) {
                let id = profile
                    .file_name()
                    .and_then(|s| s.to_str())
                    .and_then(|name| uuid::Uuid::parse_str(name).ok())
                    .unwrap_or_else(|| {
                        uuid::Uuid::new_v5(
                            &uuid::Uuid::NAMESPACE_URL,
                            profile.to_string_lossy().as_bytes(),
                        )
                    });
                builder.with_data_store_identifier(*id.as_bytes())
            } else {
                builder.with_incognito(true)
            }
        };
        let view = Rc::new(builder.build_as_child(window).ok()?);
        let task = cx.spawn_in(window, async move |this, cx| {
            while loads.recv().await.is_some() {
                if this
                    .update_in(cx, |this, _, cx| {
                        if let Some(engine) = &this.engine {
                            this.current = engine.view.url().ok().and_then(|s| secure(&s));
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Some(Self { view, _loads: task })
    }

    pub(super) fn navigate(&self, action: Action, home: &str) -> bool {
        match action {
            Action::Back => self.view.evaluate_script("history.back()"),
            Action::Forward => self.view.evaluate_script("history.forward()"),
            Action::Reload => self.view.reload(),
            Action::Home => self.view.load_url(home),
        }
        .is_ok()
    }

    pub(super) fn close(self, _: &mut Window, _: &mut App) {
        drop(self.view.set_visible(false));
        drop(self.view.focus_parent());
    }

    pub(super) fn render(&self, _: &mut Window, cx: &mut Context<StorePane>) -> AnyElement {
        let view = Rc::downgrade(&self.view);
        let pane = cx.weak_entity();
        canvas(
            move |bounds, window, cx| {
                let Some(view) = view.upgrade() else { return };
                let visible = f32::from(bounds.size.width) > 0.
                    && f32::from(bounds.size.height) > 0.
                    && !irori_ui::focus_zones::has_active_modal(window, cx);
                let rect = wry::Rect {
                    position: LogicalPosition::new(
                        f64::from(f32::from(bounds.origin.x)),
                        f64::from(f32::from(bounds.origin.y)),
                    )
                    .into(),
                    size: LogicalSize::new(
                        f64::from(f32::from(bounds.size.width)),
                        f64::from(f32::from(bounds.size.height)),
                    )
                    .into(),
                };
                if (visible && view.set_bounds(rect).is_err()) || view.set_visible(visible).is_err()
                {
                    window.defer(cx, move |w, cx| {
                        drop(pane.update(cx, |this, cx| this.fail(w, cx)));
                    });
                }
            },
            |_, _, _, _| {},
        )
        .size_full()
        .into_any_element()
    }
}
