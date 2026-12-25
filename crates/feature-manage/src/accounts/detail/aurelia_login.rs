//! QR code login dialog for the optional external Aurelia CLI
//! (`aurelia --json login --qr`).
//!
//! Never collects Steam passwords or tokens inside Irori: Aurelia owns the
//! entire Steam sign-in flow and streams `qr_challenge` / `qr_scanned` events
//! on stderr while keeping stdin open for cooperative cancellation.

use std::rc::Rc;
use std::sync::Arc;

use futures::StreamExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, IntoElement, ObjectFit, ParentElement as _, Render,
    RenderImage, SharedString, Styled as _, StyledImage as _, Window, div, img, px, white,
};
use irori_core::Runner;
use irori_core::process::CancellationToken;
use irori_runtime::aurelia::LocatedAurelia;
use irori_ui::backend;
use irori_ui::components::{
    CapsuleBtn, ModalShellSpec, close_modal_button, modal_footer, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::{AureliaQrEvent, AureliaSessionState, SteamPort};
use irori_ui::theme::UiColors;

use crate::common::notify_success;

use super::aurelia::aurelia_ops;

/// Pixel size per QR module (integer scale keeps edges sharp at any DPI).
const QR_MODULE_PX: u32 = 8;
/// Standard 4-module white quiet zone around the QR matrix.
const QR_QUIET_MODULES: u32 = 4;

/// Render a QR code URL into an uncompressed BGRA/RGBA [`RenderImage`].
/// Black and white pixels are channel-order invariant between RGBA and BGRA.
pub(crate) fn render_qr_image(url: &str) -> anyhow::Result<Arc<RenderImage>> {
    let code = qrcode::QrCode::new(url.as_bytes())
        .map_err(|e| anyhow::anyhow!("Couldn't encode QR code: {e}"))?;
    let modules = code.width() as u32;
    let total_modules = modules + QR_QUIET_MODULES * 2;
    let side = total_modules * QR_MODULE_PX;
    let mut pixels = vec![255u8; (side * side * 4) as usize];

    for my in 0..modules {
        for mx in 0..modules {
            if code[(mx as usize, my as usize)] == qrcode::Color::Dark {
                let x0 = (mx + QR_QUIET_MODULES) * QR_MODULE_PX;
                let y0 = (my + QR_QUIET_MODULES) * QR_MODULE_PX;
                for dy in 0..QR_MODULE_PX {
                    let row = ((y0 + dy) * side) as usize;
                    for dx in 0..QR_MODULE_PX {
                        let idx = (row + (x0 + dx) as usize) * 4;
                        pixels[idx] = 0;
                        pixels[idx + 1] = 0;
                        pixels[idx + 2] = 0;
                        pixels[idx + 3] = 255;
                    }
                }
            }
        }
    }

    let buffer = image::RgbaImage::from_raw(side, side, pixels)
        .ok_or_else(|| anyhow::anyhow!("QR image buffer size mismatch"))?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

enum QrLoginState {
    Starting,
    ShowingQr(Arc<RenderImage>),
    Scanned,
    Failed(SharedString),
}

struct AureliaLoginDialog {
    steam: Arc<dyn SteamPort>,
    fallback: Option<LocatedAurelia>,
    state: QrLoginState,
    retired: Option<Arc<RenderImage>>,
    cancel: CancellationToken,
    attempt_gen: u64,
    closed: bool,
}

impl AureliaLoginDialog {
    fn new(
        steam: Arc<dyn SteamPort>,
        fallback: Option<LocatedAurelia>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            steam,
            fallback,
            state: QrLoginState::Starting,
            retired: None,
            cancel: CancellationToken::new(),
            attempt_gen: 0,
            closed: false,
        };
        this.start(window, cx);
        this
    }

    fn clear_images(&mut self, cx: &mut Context<Self>) {
        if let Some(old) = self.retired.take() {
            cx.drop_image(old, None);
        }
        if let QrLoginState::ShowingQr(img) =
            std::mem::replace(&mut self.state, QrLoginState::Starting)
        {
            cx.drop_image(img, None);
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.closed = true;
        self.cancel.cancel();
        self.clear_images(cx);
    }

    fn set_qr_image(&mut self, next: Arc<RenderImage>, cx: &mut Context<Self>) {
        if let Some(old) = self.retired.take() {
            cx.drop_image(old, None);
        }
        if let QrLoginState::ShowingQr(prev) = &self.state {
            self.retired = Some(prev.clone());
        }
        self.state = QrLoginState::ShowingQr(next);
        cx.notify();
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel.cancel();
        self.clear_images(cx);
        self.cancel = CancellationToken::new();
        self.attempt_gen = self.attempt_gen.wrapping_add(1);
        let generation = self.attempt_gen;
        self.state = QrLoginState::Starting;
        cx.notify();

        let (tx, mut rx) = futures::channel::mpsc::unbounded::<AureliaQrEvent>();
        let steam = self.steam.clone();
        let fallback = self.fallback.clone();
        let cancel = self.cancel.clone();
        let task = irori_ui::run(cx, async move {
            steam
                .aurelia_login_qr(
                    fallback,
                    Box::new(move |event| {
                        let _ = tx.unbounded_send(event);
                    }),
                    cancel,
                )
                .await
        });

        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = rx.next().await {
                let keep_going = this
                    .update(cx, |this, cx| {
                        if this.closed || this.attempt_gen != generation {
                            return false;
                        }
                        match event {
                            AureliaQrEvent::Challenge(url) => match render_qr_image(&url) {
                                Ok(image) => this.set_qr_image(image, cx),
                                Err(e) => {
                                    this.state = QrLoginState::Failed(format!("{e:#}").into());
                                    cx.notify();
                                }
                            },
                            AureliaQrEvent::Scanned => {
                                this.state = QrLoginState::Scanned;
                                cx.notify();
                            }
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();

        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.closed || this.attempt_gen != generation {
                    return;
                }
                match result {
                    Ok(login) => {
                        let session = AureliaSessionState::LoggedIn {
                            account: login.account.clone(),
                            steam_id: login.steam_id,
                        };
                        if let Some(store) = crate::steam_library::steam_store(cx) {
                            store.set_aurelia_session(session.clone());
                        }
                        let ops = aurelia_ops(cx);
                        ops.update(cx, |s, cx| {
                            s.session = session;
                            s.checking_session = false;
                            cx.notify();
                        });
                        let msg = match login.account.as_deref().filter(|a| !a.is_empty()) {
                            Some(account) => t_args(
                                "manage.steam.aurelia.qr_success_named",
                                &[("account", account)],
                            ),
                            None => t("manage.steam.aurelia.qr_success"),
                        };
                        notify_success(msg, window, cx);
                        let b = backend(cx);
                        irori_ui::run(cx, async move {
                            b.refresh_updates().await;
                            Ok(())
                        })
                        .detach();
                        this.close(cx);
                        window.close_dialog(cx);
                    }
                    Err(e) => {
                        if this.cancel.is_cancelled() {
                            return;
                        }
                        this.state = QrLoginState::Failed(format!("{e:#}").into());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for AureliaLoginDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let radius = cx.theme().radius;

        let body: AnyElement = match &self.state {
            QrLoginState::Starting => v_flex()
                .w_full()
                .py_8()
                .items_center()
                .gap_3()
                .child(Spinner::new().large())
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("manage.steam.aurelia.qr_connecting")),
                )
                .into_any_element(),
            QrLoginState::ShowingQr(qr_image) => v_flex()
                .w_full()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .p_3()
                        .rounded(radius)
                        .bg(white())
                        .border_1()
                        .border_color(c.hairline)
                        .child(
                            div().size(px(224.)).child(
                                img(qr_image.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            ),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(c.fg)
                        .text_center()
                        .child(t("manage.steam.aurelia.qr_instructions")),
                )
                .into_any_element(),
            QrLoginState::Scanned => v_flex()
                .w_full()
                .py_8()
                .items_center()
                .gap_3()
                .child(Spinner::new().large())
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(c.fg)
                        .text_center()
                        .child(t("manage.steam.aurelia.qr_scanned")),
                )
                .into_any_element(),
            QrLoginState::Failed(err) => v_flex()
                .w_full()
                .gap_3()
                .child(Alert::error("aurelia-qr-login-error", err.clone()))
                .child(h_flex().w_full().justify_end().child(CapsuleBtn {
                    icon: Some(IconName::RefreshCw),
                    on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                        this.start(window, cx);
                    }))),
                    ..CapsuleBtn::primary(
                        "aurelia-qr-login-retry",
                        t("manage.steam.aurelia.qr_retry"),
                    )
                }))
                .into_any_element(),
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(body)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .p_2p5()
                    .rounded(radius)
                    .bg(c.secondary.opacity(0.45))
                    .border_1()
                    .border_color(c.hairline)
                    .child(
                        Icon::new(IconName::SquareTerminal)
                            .xsmall()
                            .text_color(c.muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("manage.steam.aurelia.qr_terminal_hint")),
                    ),
            )
            .into_any_element()
    }
}

/// Open the Aurelia QR code login modal. If no Aurelia binary is currently
/// available, navigates to `Stores > Steam` instead so the user can configure it.
pub fn open_aurelia_login_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let steam = crate::steam_library::steam_store(cx);
    let fallback = aurelia_ops(cx).read(cx).located.clone();
    let Some(steam) = steam.filter(|s| s.has_aurelia_client() || fallback.is_some()) else {
        crate::request_store_runner(Runner::Steam, cx);
        irori_ui::navigate(irori_ui::Route::Stores, cx);
        return;
    };
    let dialog = cx.new(|cx| AureliaLoginDialog::new(steam, fallback, window, cx));
    let on_close_dialog = dialog.clone();
    let spec = ModalShellSpec {
        on_close: Some(Rc::new(move |_, cx| {
            on_close_dialog.update(cx, |d, cx| d.close(cx));
        })),
        ..ModalShellSpec::new(t("manage.steam.aurelia.qr_title"), 26.0)
    };
    open_modal_shell(
        spec,
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        Some(Rc::new(|_, cx| {
            modal_footer(
                None,
                vec![close_modal_button(
                    "aurelia-qr-login-cancel",
                    t("manage.login.cancel"),
                )],
                cx,
            )
        })),
        window,
        cx,
    );
}
