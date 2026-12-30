use super::*;
use gpui_kit::{AppContext as _, Context, IntoElement, Render, WindowOptions, div};

struct BlankView;

impl Render for BlankView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui_kit::test]
fn resolves_aurelia_auth_required_with_login_action(cx: &mut gpui_kit::TestAppContext) {
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| BlankView))
            .expect("window")
    });

    let auth_err: anyhow::Error = AureliaAuthRequired::new("Aurelia: not logged in", None).into();
    let handled = cx
        .update_window(handle, |_, window, cx| {
            resolve_with_title("Couldn't sync saves", &auth_err, window, cx)
        })
        .expect("window");
    assert!(handled);

    let wrapped = anyhow::Error::from(AureliaAuthRequired::new("not logged in", None))
        .context("Workshop failed");
    let handled_wrapped = cx
        .update_window(handle, |_, window, cx| {
            resolve_with_title("Workshop failed", &wrapped, window, cx)
        })
        .expect("window");
    assert!(handled_wrapped);

    let unrelated = anyhow::anyhow!("network timeout");
    let ignored = cx
        .update_window(handle, |_, window, cx| {
            resolve_with_title("Workshop failed", &unrelated, window, cx)
        })
        .expect("window");
    assert!(!ignored);
}
