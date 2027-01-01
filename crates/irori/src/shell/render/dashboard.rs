use super::*;
impl AppShell {
    pub(super) fn search_at(
        at: irori_settings_schema::settings::widgets::Trigger,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        (crate::palette::desktop::search(cx).trigger == at).then(|| {
            h_flex()
                .justify_center()
                .w_full()
                .py_1()
                .child(crate::title_bar::search_pill(
                    cx.listener(|this, _, w, cx| this.palette.open(w, cx)),
                    cx,
                ))
                .into_any_element()
        })
    }
    fn widgets(
        id: Option<&irori_core::GameId>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        use irori_settings_schema::settings::widgets::Zone;
        #[cfg(feature = "feature-extensions")]
        if id.is_some()
            && let Some(panel) = irori_extensions_ui::slot_host::placement::game_widgets(cx)
        {
            return Some(panel);
        }
        let panel = crate::palette::desktop::panel(cx)?;
        let zone = if id.is_some() {
            Zone::Game
        } else {
            Zone::Sidebar
        };
        if !panel.in_zone(zone) {
            return None;
        }
        let render = irori_ui::hooks::addons::hook(cx, |h| h.widget_panel)?;
        let game = id.and_then(|id| irori_ui::backend(cx).game(id));
        Some(render((panel, zone, game), window, cx))
    }
    pub(super) fn extra_widgets(
        horizontal: bool,
        collapsed: bool,
        layout: navigation::Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        (!horizontal && !collapsed).then(|| {
            v_flex()
                .w_full()
                .when(!layout.custom_search(), |d| {
                    d.children(Self::search_at(
                        irori_settings_schema::settings::widgets::Trigger::Sidebar,
                        cx,
                    ))
                })
                .children(Self::widgets(None, window, cx))
        })
    }
    pub(super) fn desktop_panel(
        content: AnyElement,
        route: &Route,
        show_sidebar: bool,
        layout: navigation::Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let content = if let Route::Game(id) = route
            && let Some(widgets) = Self::widgets(Some(id), window, cx)
        {
            v_flex()
                .size_full()
                .child(widgets)
                .child(div().flex_1().min_h_0().w_full().child(content))
                .into_any_element()
        } else {
            content
        };
        #[cfg(feature = "feature-extensions")]
        let content = if matches!(route, Route::Stats | Route::Game(_))
            && let Some(entry) = irori_extensions_ui::slot_host::placement::desktop_entry(
                matches!(route, Route::Game(_)),
                cx,
            ) {
            v_flex()
                .size_full()
                .child(entry)
                .child(div().flex_1().min_h_0().w_full().child(content))
                .into_any_element()
        } else {
            content
        };
        let bottom = show_sidebar
            .then_some(layout)
            .filter(|layout| !layout.custom_search())
            .and_then(|_| {
                Self::search_at(
                    irori_settings_schema::settings::widgets::Trigger::Bottom,
                    cx,
                )
            });
        (content, bottom)
    }
    pub(super) fn counts(cx: &App) -> (usize, usize) {
        let downloads = {
            let d = models(cx).downloads.read(cx);
            d.queue.active.len() + d.web.active.len()
        };
        let updates = models(cx).library.read(cx).updates.len()
            + models(cx).components.read(cx).report.pending().count()
            + usize::from(models(cx).app_update.read(cx).status.has_update());
        (downloads, updates)
    }
}
