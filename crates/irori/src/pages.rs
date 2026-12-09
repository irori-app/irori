//! Route → view mapping. Long-lived views (library, downloads) are kept across
//! navigation so scroll position and filters survive; detail views are
//! rebuilt when their subject changes.

use gpui_kit::{AnyView, AppContext as _, Context, Entity, Focusable as _, Subscription, Window};
use irori_ui::Route;

#[derive(Default)]
pub struct Pages {
    current: Option<(Route, AnyView)>,
    downloads: Option<Entity<irori_manage::DownloadsView>>,
    stores: Option<Entity<irori_manage::StoresView>>,
    settings: Option<Entity<irori_settings::SettingsView>>,
    library: Option<Entity<irori_library::LibraryView>>,
    /// Subscription to the current game page (replaced with the page).
    game_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

/// Top-level cached page bucket used to decide when a route switch leaves a
/// long-lived view (so switching between Settings sub-sections stays in
/// `PageBucket::Settings` instead of clearing Settings caches).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageBucket {
    Library,
    Downloads,
    Stores,
    Settings,
    Other,
}

fn page_bucket(route: &Route) -> PageBucket {
    match route {
        Route::Library => PageBucket::Library,
        Route::Downloads => PageBucket::Downloads,
        Route::Stores => PageBucket::Stores,
        Route::Settings(section)
            if matches!(section.as_ref(), "accounts" | "account" | "login") =>
        {
            PageBucket::Stores
        }
        Route::Settings(_) | Route::WineManager | Route::Emulators => PageBucket::Settings,
        _ => PageBucket::Other,
    }
}

impl Pages {
    pub fn view<V: 'static>(
        &mut self,
        route: &Route,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyView {
        if let Some((r, v)) = &self.current
            && r == route
        {
            return v.clone();
        }
        let prev = self.current.as_ref().map(|(r, _)| r.clone());
        if let Some(prev_route) = &prev {
            self.on_leave(prev_route, route, window, cx);
        }
        let view = self.build(route, window, cx);
        self.current = Some((route.clone(), view.clone()));
        if prev.is_some() {
            cx.defer(|_| irori_core::util::release_freed_memory());
        }
        view
    }

    fn on_leave<V: 'static>(
        &mut self,
        prev: &Route,
        next: &Route,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        let prev_bucket = page_bucket(prev);
        let next_bucket = page_bucket(next);
        if prev_bucket != next_bucket {
            match prev_bucket {
                PageBucket::Library => {
                    if let Some(library) = &self.library {
                        library.update(cx, |v, cx| v.clear_inactive_caches(window, cx));
                    }
                    irori_ui::rich_text::clear_image_caches_in(window, cx);
                }
                PageBucket::Downloads => {
                    if let Some(downloads) = &self.downloads {
                        downloads.update(cx, |v, cx| v.clear_inactive_caches(window, cx));
                    }
                }
                PageBucket::Stores => {
                    if let Some(stores) = &self.stores {
                        stores.update(cx, |v, cx| v.clear_inactive_caches(window, cx));
                    }
                }
                PageBucket::Settings => {
                    if let Some(settings) = &self.settings {
                        settings.update(cx, |v, cx| v.clear_inactive_caches(window, cx));
                    }
                }
                PageBucket::Other => {}
            }
        }
        if matches!(prev, Route::Game(_)) {
            self.game_subscription = None;
            irori_ui::rich_text::clear_image_caches_in(window, cx);
        }
    }

    fn build<V: 'static>(
        &mut self,
        route: &Route,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyView {
        match route {
            Route::Library => {
                let view = match &self.library {
                    Some(v) => v.clone(),
                    None => {
                        let v = cx.new(|cx| irori_library::LibraryView::new(window, cx));
                        self._subscriptions.push(cx.subscribe_in(
                            &v,
                            window,
                            |_, _, event, window, cx| {
                                crate::routing::library_event(event, window, cx)
                            },
                        ));
                        self.library = Some(v.clone());
                        v
                    }
                };
                let focus = view.read(cx).focus_handle(cx);
                window.defer(cx, move |window, cx| focus.focus(window, cx));
                view.into()
            }
            Route::Downloads => match &self.downloads {
                Some(view) => {
                    view.update(cx, |v, cx| v.refresh_install_disks(cx));
                    view.clone().into()
                }
                None => {
                    let view = cx.new(|cx| irori_manage::DownloadsView::new(window, cx));
                    self.downloads = Some(view.clone());
                    view.into()
                }
            },
            Route::WineManager => self.settings_view("wine-manager", window, cx),
            Route::Emulators => self.settings_view("emulators", window, cx),
            Route::Stores => self.stores_view(window, cx),
            Route::Settings(section)
                if matches!(section.as_ref(), "accounts" | "account" | "login") =>
            {
                irori_manage::request_stores_tab("stores", cx);
                self.stores_view(window, cx)
            }
            Route::Settings(section) => {
                let section = section.clone();
                self.settings_view(&section, window, cx)
            }
            Route::Game(id) => {
                let id = id.clone();
                let page = cx.new(|cx| irori_game::GamePage::new(id, window, cx));
                self.game_subscription =
                    Some(
                        cx.subscribe_in(&page, window, |_, page, event, window, cx| {
                            crate::routing::game_event(page, event, window, cx)
                        }),
                    );
                page.into()
            }
            // Rebuilt on each visit so the numbers are fresh.
            Route::Stats => cx
                .new(|cx| irori_library::StatsView::new(window, cx))
                .into(),
            Route::YearInReview(year) => {
                let year = *year;
                cx.new(|cx| irori_library::YearReviewView::new(year, window, cx))
                    .into()
            }
            Route::Onboarding => cx
                .new(|cx| irori_manage::OnboardingView::new(window, cx))
                .into(),
            Route::BigPicture => cx
                .new(|cx| irori_bigpicture::BigPictureView::new(window, cx))
                .into(),
            Route::GameSettings(id, section) => {
                let (id, section) = (id.clone(), section.clone());
                cx.new(|cx| irori_settings::GameSettingsView::new(id, section, window, cx))
                    .into()
            }
        }
    }
    fn stores_view<V: 'static>(&mut self, window: &mut Window, cx: &mut Context<V>) -> AnyView {
        match &self.stores {
            Some(view) => view.clone().into(),
            None => {
                let view = cx.new(|cx| irori_manage::StoresView::new(window, cx));
                self.stores = Some(view.clone());
                view.into()
            }
        }
    }

    fn settings_view<V: 'static>(
        &mut self,
        section: &str,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyView {
        match &self.settings {
            Some(view) => {
                view.update(cx, |v, cx| v.set_section(section, window, cx));
                view.clone().into()
            }
            None => {
                let section = section.to_string().into();
                let view = cx.new(|cx| irori_settings::SettingsView::new(section, window, cx));
                self.settings = Some(view.clone());
                view.into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_bucket_groups_equivalent_cached_routes() {
        assert_eq!(page_bucket(&Route::Library), PageBucket::Library);
        assert_eq!(page_bucket(&Route::Downloads), PageBucket::Downloads);
        assert_eq!(page_bucket(&Route::Stores), PageBucket::Stores);
        assert_eq!(
            page_bucket(&Route::Settings("accounts".into())),
            PageBucket::Stores
        );
        assert_eq!(
            page_bucket(&Route::Settings("general".into())),
            PageBucket::Settings
        );
        assert_eq!(page_bucket(&Route::WineManager), PageBucket::Settings);
        assert_eq!(page_bucket(&Route::Emulators), PageBucket::Settings);
        assert_eq!(page_bucket(&Route::Stats), PageBucket::Other);
    }
}
