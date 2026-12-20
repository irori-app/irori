//! The LaunchBox panel of Advanced -> Artwork & metadata, directly under the
//! `iroriLaunchBox` toggle: displays the stored game list size as a compact
//! status strip and, while the switch is off with a list still on disk, offers
//! a confirmed 1-click remove button.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div,
};
use irori_core::util::format_bytes;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;

use crate::stores::LaunchBoxStore;
use crate::widgets::{CAPSULE_RADIUS, ConfirmDialogSpec, muted, open_confirm_dialog};

pub(crate) fn should_show_row(enabled: bool, stored: Option<Option<u64>>) -> bool {
    enabled || matches!(stored, Some(Some(_)))
}

pub(crate) struct LaunchBoxPanel {
    store: Arc<dyn LaunchBoxStore>,
    stored: Option<Option<u64>>,
    removing: bool,
    downloading: bool,
    _subscriptions: Vec<Subscription>,
}

impl LaunchBoxPanel {
    pub(crate) fn new(store: Arc<dyn LaunchBoxStore>, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let library = models(cx).library.clone();
        let mut this = Self {
            store,
            stored: None,
            removing: false,
            downloading: false,
            _subscriptions: vec![
                cx.observe(&settings, |this, _, cx| this.measure(cx)),
                cx.observe(&library, |this, _, cx| this.measure(cx)),
            ],
        };
        this.measure(cx);
        this
    }

    pub(crate) fn has_visible_content(&self, cx: &App) -> bool {
        should_show_row(models(cx).settings.read(cx).app.launchbox, self.stored)
    }

    fn measure(&mut self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let task =
            irori_ui::state::run_infallible(cx, async move { store.launchbox_stored().await });
        cx.spawn(async move |this, cx| {
            let stored = task.await;
            let _ = this.update(cx, |this, cx| {
                let measured = stored.flatten();
                if measured.is_some() {
                    this.downloading = false;
                }
                this.stored = Some(measured);
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_remove(&mut self, size: u64, window: &mut Window, cx: &mut Context<Self>) {
        let (this, size) = (cx.entity().downgrade(), format_bytes(size));
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "launchbox-remove",
                icon: IconName::Trash,
                title: t("settings.launchbox.remove_title"),
                description: t_args("settings.launchbox.remove_body", &[("size", &size)]),
                confirm_label: t("settings.launchbox.remove"),
                danger: true,
            },
            move |window, cx| {
                let _ = this.update(cx, |this, cx| this.remove(window, cx));
            },
            window,
            cx,
        );
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.removing {
            return;
        }
        self.removing = true;
        cx.notify();
        let store = self.store.clone();
        let task = irori_ui::run(cx, async move { store.remove_launchbox().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.removing = false;
                let notice = match result {
                    Ok(()) => Notification::success(t("settings.launchbox.removed")),
                    Err(e) => Notification::error(format!("{e:#}"))
                        .title(t("settings.launchbox.remove_failed")),
                };
                window.push_notification(notice, cx);
                this.measure(cx);
            });
        })
        .detach();
    }
}

impl Render for LaunchBoxPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (on, c) = (models(cx).settings.read(cx).app.launchbox, UiColors::of(cx));
        let box_panel = surface_inset(cx)
            .flex()
            .flex_col()
            .w_full()
            .px_3()
            .py_2p5()
            .gap_2();
        let Some(stored) = self.stored else {
            return box_panel.child(muted(t("settings.launchbox.looking"), cx));
        };
        let (badge, text) = match stored {
            Some(size) => {
                let sz = format_bytes(size);
                (
                    Pill::tonal(
                        t_args("settings.launchbox.stored_badge", &[("size", &sz)]),
                        PillTone::Info,
                    ),
                    t_args("settings.launchbox.stored", &[("size", &sz)]),
                )
            }
            None => (
                Pill::neutral(t("settings.launchbox.not_stored_badge")),
                t("settings.launchbox.none"),
            ),
        };
        box_panel
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(badge)
                    .child(div().flex_1().min_w_0().text_xs().child(text))
                    .when(on && stored.is_none(), |row| {
                        row.child(
                            Button::new("launchbox-download-now")
                                .primary()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::ArrowDown)
                                .label(t("settings.launchbox.download"))
                                .disabled(self.downloading)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.downloading {
                                        return;
                                    }
                                    this.downloading = true;
                                    cx.notify();
                                    irori_ui::hooks::download_launchbox(window, cx);
                                })),
                        )
                    })
                    .when_some(stored.filter(|_| !on), |row, size| {
                        row.child(
                            Button::new("launchbox-remove")
                                .ghost()
                                .danger()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Trash)
                                .label(t("settings.launchbox.remove"))
                                .loading(self.removing)
                                .disabled(self.removing)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.confirm_remove(size, window, cx)
                                })),
                        )
                    }),
            )
            .when(!on && stored.is_some(), |body| {
                body.child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("settings.launchbox.off_hint")),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_row_when_off_and_nothing_stored() {
        assert!(!should_show_row(false, None));
        assert!(!should_show_row(false, Some(None)));
        assert!(should_show_row(false, Some(Some(112_000_000))));
        assert!(should_show_row(true, None));
        assert!(should_show_row(true, Some(None)));
        assert!(should_show_row(true, Some(Some(112_000_000))));
    }
}
