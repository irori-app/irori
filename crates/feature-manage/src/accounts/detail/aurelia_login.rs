//! QR code login dialog for the optional external Aurelia CLI
//! (`aurelia --json login --qr`).
//!
//! Never collects Steam passwords or tokens inside Irori: Aurelia owns the
//! entire Steam sign-in flow and streams `qr_challenge` / `qr_scanned` events
//! on stderr while keeping stdin open for cooperative cancellation.

use std::sync::Arc;

use futures::StreamExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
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
use irori_steam::aurelia::{AureliaClient, AureliaQrEvent, AureliaSessionState};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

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
    client: AureliaClient,
    state: QrLoginState,
    retired: Option<Arc<RenderImage>>,
    cancel: CancellationToken,
    attempt_gen: u64,
    closed: bool,
}

impl AureliaLoginDialog {
    fn new(client: AureliaClient, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            client,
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
        let client = self.client.clone();
        let cancel = self.cancel.clone();
        let task = irori_ui::run(cx, async move {
            client
                .login_qr(
                    move |event| {
                        let _ = tx.unbounded_send(event);
                    },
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
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let radius = theme.radius;
        let border = irori_ui::surface::hairline_color(cx);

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
                        .text_color(muted)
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
                        .border_color(border)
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
                        .text_color(fg)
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
                        .text_color(fg)
                        .text_center()
                        .child(t("manage.steam.aurelia.qr_scanned")),
                )
                .into_any_element(),
            QrLoginState::Failed(err) => v_flex()
                .w_full()
                .gap_3()
                .child(Alert::error("aurelia-qr-login-error", err.clone()))
                .child(
                    h_flex().w_full().justify_end().child(
                        Button::new("aurelia-qr-login-retry")
                            .small()
                            .primary()
                            .rounded_full()
                            .icon(IconName::RefreshCw)
                            .label(t("manage.steam.aurelia.qr_retry"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start(window, cx);
                            })),
                    ),
                )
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
                    .bg(theme.secondary.opacity(0.45))
                    .border_1()
                    .border_color(border)
                    .child(
                        Icon::new(IconName::SquareTerminal)
                            .xsmall()
                            .text_color(muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.steam.aurelia.qr_terminal_hint")),
                    ),
            )
            .child(
                h_flex().w_full().justify_end().child(
                    Button::new("aurelia-qr-login-cancel")
                        .small()
                        .ghost()
                        .rounded_full()
                        .label(t("manage.login.cancel"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close(cx);
                            window.close_dialog(cx);
                        })),
                ),
            )
            .into_any_element()
    }
}

/// Open the Aurelia QR code login modal. If no Aurelia binary is currently
/// available, navigates to `Stores > Steam` instead so the user can configure it.
pub fn open_aurelia_login_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let client = crate::steam_library::steam_store(cx)
        .and_then(|s| s.aurelia_client())
        .or_else(|| {
            aurelia_ops(cx)
                .read(cx)
                .located
                .as_ref()
                .map(AureliaClient::from_located)
        });
    let Some(client) = client else {
        crate::request_store_runner(Runner::Steam, cx);
        irori_ui::navigate(irori_ui::Route::Stores, cx);
        return;
    };
    let dialog = cx.new(|cx| AureliaLoginDialog::new(client, window, cx));
    let width = window.rem_size() * 26.;
    let title = t("manage.steam.aurelia.qr_title");
    window.open_dialog(cx, move |d, _, _| {
        let on_close = dialog.clone();
        d.title(title.clone())
            .width(width)
            .child(dialog.clone())
            .on_close(move |_, _, cx| on_close.update(cx, |d, cx| d.close(cx)))
    });
}
