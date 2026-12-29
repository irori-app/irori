use super::*;
use gpui_kit::{AppContext as _, VisualTestContext, WindowOptions};
use irori_core::Runner;

#[gpui_kit::test]
fn external_launcher_dialog_offers_settings_and_unsandboxed_launch(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::i18n::register(crate::i18n::CATALOGS);
        crate::theme::install(cx);
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| gpui_kit::Empty)
        })
        .expect("open test window")
    });
    let id = GameId::new(Runner::Sideload, "starfield-shortcut");
    let err = anyhow::Error::from(SandboxUnavailable {
        problem: SandboxProblem::ExternalLauncher {
            detail: "C:\\Games\\Starfield.lnk".into(),
        },
    });
    let handled = cx
        .update_window(handle, |_, window, cx| {
            resolve(&id, &LaunchParams::default(), &err, window, cx)
        })
        .expect("window open");
    assert!(handled);
    cx.run_until_parked();

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(vcx.debug_bounds("sandbox-problem-settings").is_some());
    assert!(
        vcx.debug_bounds("sandbox-problem-run-unsandboxed")
            .is_some()
    );
    assert!(vcx.debug_bounds("sandbox-problem-setup").is_none());
}

#[gpui_kit::test]
fn provision_failed_dialog_omits_setup_button(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::i18n::register(crate::i18n::CATALOGS);
        crate::theme::install(cx);
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| gpui_kit::Empty)
        })
        .expect("open test window")
    });
    let id = GameId::new(Runner::Gog, "tomb-raider");
    let err = anyhow::Error::from(SandboxUnavailable {
        problem: SandboxProblem::ProvisionFailed {
            detail: "Windows Firewall refused to update the sandbox rule".into(),
        },
    });
    let handled = cx
        .update_window(handle, |_, window, cx| {
            resolve(&id, &LaunchParams::default(), &err, window, cx)
        })
        .expect("window open");
    assert!(handled);
    cx.run_until_parked();

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(vcx.debug_bounds("sandbox-problem-settings").is_some());
    assert!(vcx.debug_bounds("sandbox-problem-setup").is_none());
}
