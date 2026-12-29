use super::*;
use gpui_kit::{AppContext as _, Context, IntoElement, Render, WindowOptions, div};
use irori_core::{GameId, Runner};
use irori_services::LaunchParams;

struct BlankView;

impl Render for BlankView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui_kit::test]
fn resolves_steam_auto_login_required_via_launch_and_client_action(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::i18n::register(crate::i18n::CATALOGS);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| BlankView))
            .expect("window")
    });
    let id = GameId::new(Runner::Steam, "620");

    let named_err: anyhow::Error = SteamAutoLoginRequired::new(Some("Charlie".into())).into();
    let handled = cx
        .update_window(handle, |_, window, cx| {
            crate::save_conflict::resolve_launch_error(
                &id,
                LaunchParams::default(),
                &named_err,
                window,
                cx,
            )
        })
        .expect("window");
    assert!(handled);

    let wrapped_err =
        anyhow::Error::from(SteamAutoLoginRequired::new(None)).context("Couldn't open Steam");
    let handled_client = cx
        .update_window(handle, |_, window, cx| {
            resolve_with_title("Couldn't open Steam", &wrapped_err, window, cx)
        })
        .expect("window");
    assert!(handled_client);

    let unrelated = anyhow::anyhow!("some other error");
    let handled_unrelated = cx
        .update_window(handle, |_, window, cx| {
            resolve_with_title("Couldn't open Steam", &unrelated, window, cx)
        })
        .expect("window");
    assert!(!handled_unrelated);
}
