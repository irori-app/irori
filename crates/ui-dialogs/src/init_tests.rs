use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, Render, Styled as _, VisualTestContext, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use irori_core::{AureliaAuthRequired, SteamAutoLoginRequired};

struct RootHost;

impl Render for RootHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

#[gpui_kit::test]
fn init_wires_toast_error_resolvers_and_volatile_cache_clearer(cx: &mut gpui_kit::TestAppContext) {
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(960.), px(600.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |window, cx| {
            let host = cx.new(|_| RootHost);
            cx.new(|cx| Root::new(host, window, cx))
        })
        .expect("open root test window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // Before irori_ui_dialogs::init, notify_error uses the plain fallback (unkeyed -> +2).
    let auth_err: anyhow::Error = AureliaAuthRequired::new("auth required", None).into();
    vcx.update(|window, cx| {
        let base = window.notifications(cx).len();
        irori_ui::toast::notify_error("Sync failed", &auth_err, window, cx);
        irori_ui::toast::notify_error("Sync failed", &auth_err, window, cx);
        assert_eq!(window.notifications(cx).len(), base + 2);

        // Calling init twice must stay idempotent without duplicating resolvers or clearers.
        crate::init(cx);
        crate::init(cx);

        // 1. AureliaAuthRequired now routes to the keyed 1-click Aurelia login toast (+1 total).
        let after_fallback = window.notifications(cx).len();
        irori_ui::toast::notify_error("Sync failed", &auth_err, window, cx);
        irori_ui::toast::notify_error("Sync failed", &auth_err, window, cx);
        assert_eq!(
            window.notifications(cx).len(),
            after_fallback + 1,
            "irori_ui_dialogs::init must register the keyed Aurelia auth resolver"
        );

        // 2. SteamAutoLoginRequired routes to the keyed Open Steam toast (+1 total).
        let after_aurelia = window.notifications(cx).len();
        let steam_err: anyhow::Error = SteamAutoLoginRequired::new(Some("Alex".into())).into();
        irori_ui::toast::notify_error("Steam switch failed", &steam_err, window, cx);
        irori_ui::toast::notify_error("Steam switch failed", &steam_err, window, cx);
        assert_eq!(
            window.notifications(cx).len(),
            after_aurelia + 1,
            "irori_ui_dialogs::init must register the keyed Steam switch resolver"
        );

        // 3. Unrelated errors still fall back to unkeyed plain error toasts (+2 total).
        let after_steam = window.notifications(cx).len();
        let other = anyhow::anyhow!("network timeout");
        irori_ui::toast::notify_error("Other failure", &other, window, cx);
        irori_ui::toast::notify_error("Other failure", &other, window, cx);
        assert_eq!(window.notifications(cx).len(), after_steam + 2);

        // 4. Registered volatile cache clearer runs cleanly through clear_volatile_caches.
        let _ = crate::rich_text::prepare_steam_news_cached("[b]Hello[/b]");
        irori_ui::models::clear_volatile_caches(cx);
    });
}
