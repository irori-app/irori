//! One live storefront, owned by StoresView and evicted on route leave.
//! The toolbar and the origin belong to GPUI. Web content has no app bridge.

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_core::Runner;
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, nav};
use url::Url;

use super::{
    StoresTab, StoresTabRequest, post_tab_request, request_store_runner, website_url_and_blurb,
};

#[cfg(target_os = "linux")]
#[path = "pane/linux.rs"]
mod platform;
#[cfg(any(windows, target_os = "macos"))]
#[path = "pane/native.rs"]
mod platform;

pub(super) struct Page {
    runner: Runner,
    home: &'static str,
    initial: String,
    from_game: bool,
}

fn secure(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.as_str().len() <= 8192)
        .then_some(url)
}

fn same_store(home: &str, raw: &str) -> bool {
    secure(home)
        .zip(secure(raw))
        .is_some_and(|(home, url)| home.origin() == url.origin())
}

/// Route known store links to the pane. Never seed a store's profile with a
/// third-party URL from imported game metadata.
pub fn browse_store(runner: Runner, url: Option<String>, _window: &mut Window, cx: &mut App) {
    let Some((home, _)) = website_url_and_blurb(runner.clone()) else {
        if let Some(valid) = url.as_deref().and_then(irori_ui::web_url) {
            cx.open_url(&valid);
        }
        return;
    };
    let initial = url.unwrap_or_else(|| home.into());
    if !same_store(home, &initial)
        || irori_ui::models::viewer_mode(cx)
        || irori_ui::models::working_offline(cx)
    {
        if let Some(valid) = secure(&initial) {
            cx.open_url(valid.as_str());
        }
        return;
    }
    let from_game = matches!(nav::navigator(cx).read(cx).current(), Route::Game(_));
    post_tab_request(
        StoresTabRequest {
            page: Some(Page {
                runner: runner.clone(),
                home,
                initial,
                from_game,
            }),
            runner: Some(runner),
            ..StoresTabRequest::for_tab(StoresTab::Stores)
        },
        cx,
    );
    irori_ui::navigate(Route::Stores, cx);
}

#[derive(Clone, Copy)]
enum Action {
    Back,
    Forward,
    Reload,
    Home,
}

pub(super) struct StorePane {
    page: Page,
    current: Option<Url>,
    engine: Option<platform::Engine>,
    loading: bool,
}

impl StorePane {
    pub(super) fn new(page: Page, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.on_release_in(window, |this, window, cx| {
            if let Some(engine) = this.engine.take() {
                engine.close(window, cx);
            }
            if this.current.is_some() && !irori_ui::models::working_offline(cx) {
                let runner = this.page.runner.clone();
                let backend = irori_ui::backend(cx);
                irori_ui::run(cx, async move {
                    if backend.store(&runner).is_some_and(|s| s.user().is_some()) {
                        backend.refresh_store(&runner, false).await?;
                    }
                    Ok(())
                })
                .detach();
            }
        })
        .detach();
        if !cfg!(test) {
            let runner = page.runner.clone();
            let backend = irori_ui::backend(cx);
            let worker = backend.clone();
            let path =
                backend.spawn_blocking(move || crate::store_profile::for_store(&worker, &runner));
            cx.spawn_in(window, async move |this, cx| {
                let profile = path.await.ok().and_then(Result::ok);
                drop(this.update_in(cx, |this, window, cx| {
                    this.loading = false;
                    this.engine = profile
                        .and_then(|path| platform::Engine::new(&this.page, path, window, cx));
                    cx.notify();
                }));
            })
            .detach();
        }
        Self {
            page,
            current: None,
            engine: None,
            loading: !cfg!(test),
        }
    }

    fn fail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(engine) = self.engine.take() {
            engine.close(window, cx);
        }
        cx.notify();
    }

    fn button(
        &self,
        id: &'static str,
        icon: IconName,
        label: SharedString,
        action: Action,
        cx: &Context<Self>,
    ) -> CapsuleBtn {
        CapsuleBtn {
            disabled: self.engine.is_none(),
            on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                if let Some(engine) = &this.engine
                    && !engine.navigate(action, this.page.home)
                {
                    this.fail(window, cx);
                }
            }))),
            ..CapsuleBtn::icon_only(id, icon, label)
        }
    }

    fn external(&self) -> String {
        // Never hand the system a payment redirect, fragment or authorization query.
        if let Some(mut url) = self.current.clone()
            && same_store(self.page.home, url.as_str())
        {
            url.set_query(None);
            url.set_fragment(None);
            return url.into();
        }
        self.page.home.to_owned()
    }
}

impl Render for StorePane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = irori_ui::UiColors::of(cx);
        let origin = self
            .current
            .as_ref()
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_else(|| self.page.runner.store_name().into());
        let external = self.external();
        let controls = h_flex()
            .w_full()
            .gap_1()
            .px_2()
            .py_2()
            .flex_shrink_0()
            .border_b_1()
            .border_color(c.hairline)
            .child(self.button(
                "web-back",
                IconName::ArrowLeft,
                t("manage.store_window.back"),
                Action::Back,
                cx,
            ))
            .child(self.button(
                "web-forward",
                IconName::ArrowRight,
                t("manage.store_window.forward"),
                Action::Forward,
                cx,
            ))
            .child(self.button(
                "web-reload",
                IconName::RotateCw,
                t("manage.store_window.reload"),
                Action::Reload,
                cx,
            ))
            .child(self.button(
                "web-home",
                IconName::Store,
                t("manage.store_window.home"),
                Action::Home,
                cx,
            ))
            .child(
                div()
                    .id("store-origin")
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_sm()
                    .child(origin.clone())
                    .tooltip(move |window, cx| {
                        irori_ui::tooltip::plain(origin.clone(), window, cx)
                    }),
            )
            .child(CapsuleBtn {
                debug_id: Some("store-browser-external".into()),
                on_click: Some(Box::new(move |_, _, cx| cx.open_url(&external))),
                ..CapsuleBtn::icon_only(
                    "web-external",
                    IconName::ExternalLink,
                    t("manage.store_window.open_in_browser"),
                )
            })
            .child(CapsuleBtn {
                debug_id: Some("store-browser-close".into()),
                on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                    if this.page.from_game {
                        nav::go_back(cx);
                    } else {
                        request_store_runner(this.page.runner.clone(), cx);
                    }
                }))),
                ..CapsuleBtn::icon_only("web-close", IconName::X, t("ui.engine.close"))
            });
        let body = if let Some(engine) = &self.engine {
            engine.render(window, cx)
        } else if self.loading {
            div().size_full().into_any_element()
        } else {
            let runner = self.page.runner.clone();
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(t_args(
                    "manage.store_window.failed",
                    &[("store", runner.store_name())],
                ))
                .child(CapsuleBtn {
                    on_click: Some(Box::new(move |_, _, cx| {
                        super::open_store_in_browser(runner.clone(), cx)
                    })),
                    ..CapsuleBtn::outline(
                        "store-fallback",
                        t("manage.store_window.open_in_browser"),
                    )
                })
                .into_any_element()
        };
        v_flex()
            .size_full()
            .min_h_0()
            .debug_selector(|| "store-browser".into())
            .child(controls)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_store_origins_enter_a_profile() {
        let home = "https://www.gog.com/";
        assert!(same_store(home, "https://www.gog.com/en/game/example"));
        for url in [
            "https://www.gog.com.evil.invalid/",
            "http://www.gog.com/",
            "https://user@www.gog.com/",
            "https://www.gog.com:8999/",
            "file:///test",
        ] {
            assert!(!same_store(home, url));
        }
    }
}
