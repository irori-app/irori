//! Optional external Aurelia extension card in `Stores > Steam`.
//!
//! Strictly opt-in (off by default). Shows the explicit risk disclaimer right
//! beside the enable button/toggle, offers 1-click SHA-256 verified download
//! from `Drackrath/Aurelia` with inline progress, and lets users browse for a
//! custom `aurelia` binary.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::link::Link;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::install::ProgressSink;
use irori_core::process::CancellationToken;
use irori_core::settings::AppSettings;
use irori_runtime::aurelia::{AureliaSource, LocatedAurelia};
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::steam::AureliaSessionState;
use irori_ui::surface::{hairline, icon_halo};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::common::{backend_op, info_tip, notify_error, notify_success};

use super::super::model::shorten_home_path;
use super::super::widgets::{card, card_title, inner_box, tip_wrap};
use super::AccountsView;
pub(crate) use super::aurelia_session::refresh_discovery;
use super::aurelia_session::{
    AureliaBadgeState, badge_state, enable_existing_and_check_session, render_session_row,
    render_status_badge,
};

/// Official GitHub repository URL for Aurelia so users can review the project
/// and its warnings before opting in.
pub(crate) const AURELIA_GITHUB_URL: &str = "https://github.com/Drackrath/Aurelia";

/// Validated external URL for the Aurelia GitHub repository.
pub(crate) fn validated_github_url() -> Option<String> {
    irori_ui::web_url(AURELIA_GITHUB_URL)
}

/// Inputs controlling whether the "Enable Aurelia" button can be activated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EnableGate {
    pub acknowledged: bool,
    pub downloading: bool,
    pub has_binary: bool,
    pub online: bool,
    pub offered: bool,
}

/// Whether the "Enable Aurelia" button should be active.
///
/// Always returns `false` until the user explicitly checks the mandatory risk
/// acknowledgment checkbox. When no local binary is present yet, also requires
/// an online connection and an official release asset for this platform.
pub(crate) fn can_enable_aurelia(gate: EnableGate) -> bool {
    if !gate.acknowledged || gate.downloading {
        return false;
    }
    gate.has_binary || (gate.online && gate.offered)
}

/// Whether the user can disable an already-enabled Aurelia configuration.
///
/// Disabling is never blocked by the opt-in acknowledgment checkbox.
pub(crate) fn can_disable_aurelia(enabled: bool, downloading: bool) -> bool {
    enabled && !downloading
}

/// Live download, discovery, and session state for the optional Aurelia binary.
#[derive(Default)]
pub(crate) struct AureliaOps {
    pub downloading: bool,
    pub progress_pct: Option<f32>,
    pub located: Option<LocatedAurelia>,
    pub checked: bool,
    pub session: AureliaSessionState,
    pub checking_session: bool,
    pub logging_out: bool,
    /// Session-local risk acknowledgment required before enabling Aurelia.
    pub risk_acknowledged: bool,
}

struct AureliaOpsHandle(Entity<AureliaOps>);
impl Global for AureliaOpsHandle {}

pub(crate) fn aurelia_ops(cx: &mut App) -> Entity<AureliaOps> {
    if let Some(h) = cx.try_global::<AureliaOpsHandle>() {
        return h.0.clone();
    }
    let e = cx.new(|_| AureliaOps::default());
    cx.set_global(AureliaOpsHandle(e.clone()));
    e
}

struct CancelOnDrop(CancellationToken);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// 1-click download and SHA-256 verification of the official `Drackrath/Aurelia`
/// binary, then enable `iroriSteamUseAurelia`.
fn download_and_enable(window: &mut Window, cx: &mut App) {
    let ops = aurelia_ops(cx);
    let already_enabled = models(cx).settings.read(cx).app.steam_use_aurelia;
    {
        let state = ops.read(cx);
        if state.downloading || (!already_enabled && !state.risk_acknowledged) {
            return;
        }
    }
    ops.update(cx, |s, cx| {
        s.downloading = true;
        s.progress_pct = Some(0.0);
        cx.notify();
    });

    let pct_bits = Arc::new(AtomicU32::new(0));
    let pct_writer = pct_bits.clone();
    let progress: ProgressSink = Arc::new(move |p: irori_core::install::InstallProgress| {
        if let Some(pct) = p.percent {
            pct_writer.store(pct.to_bits(), Ordering::Relaxed);
        }
    });
    let cancel = CancellationToken::new();
    let cancel_guard = CancelOnDrop(cancel.clone());
    let steam = crate::steam_library::steam_store(cx);
    let b = backend(cx);

    let task = irori_ui::run(cx, async move {
        let path = irori_runtime::aurelia::install(&progress, &cancel).await?;
        let located = LocatedAurelia {
            path,
            source: AureliaSource::Managed,
            on_host: false,
        };
        if let Some(ref store) = steam {
            store.set_located_aurelia(Some(located.clone()));
        }
        b.settings.update_app(|s| s.steam_use_aurelia = true);
        let session = if let Some(ref store) = steam {
            store.refresh_aurelia_session().await
        } else {
            AureliaSessionState::Unknown
        };
        Ok::<(LocatedAurelia, AureliaSessionState), anyhow::Error>((located, session))
    });

    let ops_tick = ops.clone();
    let pct_reader = pct_bits;
    window
        .spawn(cx, async move |cx| {
            let _cancel_on_drop = cancel_guard;
            let ticker = cx.spawn(async move |cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(120))
                        .await;
                    let pct = f32::from_bits(pct_reader.load(Ordering::Relaxed));
                    let still = cx
                        .update(|_, cx| {
                            let running = ops_tick.read(cx).downloading;
                            if running {
                                ops_tick.update(cx, |s, cx| {
                                    s.progress_pct = Some(pct);
                                    cx.notify();
                                });
                            }
                            running
                        })
                        .unwrap_or(false);
                    if !still {
                        break;
                    }
                }
            });

            let result = task.await;
            drop(ticker);

            let _ = cx.update(|window, cx| {
                ops.update(cx, |s, cx| {
                    s.downloading = false;
                    s.progress_pct = None;
                    s.checking_session = false;
                    if let Ok((ref loc, ref session)) = result {
                        s.located = Some(loc.clone());
                        s.session = session.clone();
                        s.checked = true;
                    }
                    cx.notify();
                });
                match result {
                    Ok((_, AureliaSessionState::LoggedIn { .. })) => {
                        notify_success(t("manage.steam.aurelia.enabled_notice"), window, cx);
                    }
                    Ok(_) => {
                        notify_success(
                            t("manage.steam.aurelia.enabled_login_needed_notice"),
                            window,
                            cx,
                        );
                    }
                    Err(e) => {
                        notify_error(t("manage.steam.aurelia.download_failed"), &e, window, cx)
                    }
                }
            });
        })
        .detach();
}

fn browse_binary(window: &mut Window, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t("manage.steam.aurelia.browse_prompt")),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(selected))) = paths.await else {
                return;
            };
            let Some(chosen) = selected.into_iter().next() else {
                return;
            };
            let _ = cx.update(|_window, cx| {
                backend_op(cx, move |b| {
                    b.settings.update_app(|s| s.aurelia_path = Some(chosen));
                });
                refresh_discovery(cx);
            });
        })
        .detach();
}

fn clear_custom_path(cx: &mut App) {
    backend_op(cx, |b| {
        b.settings.update_app(|s| s.aurelia_path = None);
    });
    refresh_discovery(cx);
}

fn enable_aurelia(window: &mut Window, cx: &mut App) {
    let ops = aurelia_ops(cx);
    let (acknowledged, downloading, has_bin) = {
        let state = ops.read(cx);
        (
            state.risk_acknowledged,
            state.downloading,
            state.located.is_some(),
        )
    };
    if !acknowledged || downloading {
        return;
    }
    if !has_bin {
        download_and_enable(window, cx);
        return;
    }
    enable_existing_and_check_session(cx);
}

fn set_use_aurelia(on: bool, window: &mut Window, cx: &mut App) {
    if on {
        enable_aurelia(window, cx);
        return;
    }
    let ops = aurelia_ops(cx);
    ops.update(cx, |s, cx| {
        s.risk_acknowledged = false;
        s.session = AureliaSessionState::Unknown;
        s.checking_session = false;
        cx.notify();
    });
    if let Some(store) = crate::steam_library::steam_store(cx) {
        store.set_aurelia_session(AureliaSessionState::Unknown);
    }
    backend_op(cx, |b| {
        b.settings.update_app(|s| {
            s.steam_use_aurelia = false;
            s.steam_aurelia_launch = false;
        });
    });
    refresh_discovery(cx);
}

fn set_aurelia_launch(on: bool, cx: &mut App) {
    backend_op(cx, move |b| {
        b.settings.update_app(|s| s.steam_aurelia_launch = on);
    });
}

fn source_label(source: AureliaSource) -> SharedString {
    match source {
        AureliaSource::Custom => t("manage.steam.aurelia.source_custom"),
        AureliaSource::Managed => t("manage.steam.aurelia.source_managed"),
        AureliaSource::Path => t("manage.steam.aurelia.source_path"),
    }
}

impl AccountsView {
    fn aurelia_actions(
        enabled: bool,
        downloading: bool,
        has_custom_path: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            .child(tip_wrap(
                "steam-aurelia-browse-tip".into(),
                t("manage.steam.aurelia.browse_prompt"),
                CapsuleBtn {
                    icon: Some(IconName::FolderOpen),
                    disabled: downloading,
                    on_click: Some(Box::new(|_, window, cx| browse_binary(window, cx))),
                    ..CapsuleBtn::outline("steam-aurelia-browse", t("manage.steam.aurelia.browse"))
                }
                .into_any_element(),
            ))
            .when(!enabled && !downloading, |row| {
                row.child(CapsuleBtn {
                    icon: Some(IconName::ChevronUp),
                    debug_id: Some("steam-aurelia-collapse".into()),
                    a11y_label: Some(t("manage.steam.aurelia.collapse")),
                    tooltip: Some(t("manage.steam.aurelia.collapse")),
                    on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.aurelia_open = false;
                        cx.notify();
                    }))),
                    ..CapsuleBtn::new(
                        "steam-aurelia-collapse".into(),
                        irori_ui::components::CapsuleBtnVariant::Ghost,
                    )
                })
            })
            .when(has_custom_path, |row| {
                row.child(CapsuleBtn {
                    icon: Some(IconName::RotateCcw),
                    disabled: downloading,
                    on_click: Some(Box::new(|_, _, cx| clear_custom_path(cx))),
                    ..CapsuleBtn::ghost(
                        "steam-aurelia-reset-path",
                        t("manage.steam.aurelia.reset_path"),
                    )
                })
            })
            .into_any_element()
    }

    fn aurelia_header(badge: AureliaBadgeState, actions: AnyElement, cx: &App) -> gpui_kit::Div {
        let c = UiColors::of(cx);
        let accent = match badge {
            AureliaBadgeState::Active => c.success,
            AureliaBadgeState::LoginNeeded => c.warning,
            _ => c.primary,
        };
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(14.))
                    .items_center()
                    .gap_3()
                    .child(icon_halo(IconName::SquareTerminal, accent, rems(2.0), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(card_title(t("manage.steam.aurelia.title"), None, cx))
                                    .child(render_status_badge(badge, cx)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(t("manage.steam.aurelia.subtitle")),
                            ),
                    ),
            )
            .child(actions)
    }

    fn aurelia_collapsed(cx: &mut Context<Self>) -> AnyElement {
        let configure = CapsuleBtn {
            icon: Some(IconName::ChevronDown),
            debug_id: Some("steam-aurelia-expand".into()),
            on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                this.aurelia_open = true;
                cx.notify();
            }))),
            ..CapsuleBtn::primary("steam-aurelia-expand", t("manage.steam.aurelia.configure"))
        };
        card(cx)
            .id("steam-aurelia-section")
            .debug_selector(|| "steam-aurelia-section".into())
            .border_color(UiColors::of(cx).primary.opacity(0.4))
            .p_4()
            .child(Self::aurelia_header(
                AureliaBadgeState::Optional,
                configure.into_any_element(),
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn render_aurelia_card(
        &self,
        app: &AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ops_state = self.aurelia_ops.read(cx);
        let downloading = ops_state.downloading;
        if !self.aurelia_open && !app.steam_use_aurelia && !downloading {
            return Self::aurelia_collapsed(cx);
        }
        let progress_pct = ops_state.progress_pct;
        let located = ops_state.located.clone();
        let session = ops_state.session.clone();
        let checking_session = ops_state.checking_session;
        let logging_out = ops_state.logging_out;
        let risk_acknowledged = ops_state.risk_acknowledged;
        let enabled = app.steam_use_aurelia;
        let launch_enabled = app.steam_aurelia_launch;
        let has_custom_path = app.aurelia_path.is_some();
        let offered = irori_runtime::aurelia::offered();

        let c = UiColors::of(cx);
        let radius = rems(crate::accounts::widgets::INSET_RADIUS_REM);
        let badge = badge_state(enabled, located.is_some(), checking_session, &session);
        let github_link = validated_github_url().map(|url| {
            Link::new("steam-aurelia-github").href(url).text_xs().child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(t("manage.steam.aurelia.learn_more"))
                    .child(Icon::new(IconName::ExternalLink).xsmall()),
            )
        });

        let disclaimer = v_flex()
            .flex_1()
            .min_w(rems(22.))
            .justify_between()
            .gap_2p5()
            .p_3()
            .rounded(radius)
            .bg(c.warning.opacity(0.09))
            .border_1()
            .border_color(c.warning.opacity(0.30))
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_2p5()
                    .child(icon_halo(IconName::TriangleAlert, c.warning, rems(1.6), cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(c.fg)
                            .child(t("manage.steam.aurelia.warning")),
                    ),
            )
            .when_some(github_link, |panel, link| {
                panel.child(div().pl(rems(2.25)).child(link))
            });

        let progress_row = downloading.then(|| {
            let pct = progress_pct.unwrap_or(0.0);
            v_flex()
                .w_full()
                .gap_1()
                .child(Progress::new("steam-aurelia-progress").value(pct))
                .child(div().text_xs().text_color(c.muted).child(t_args(
                    "manage.steam.aurelia.download_progress",
                    &[("percent", &format!("{:.0}", pct))],
                )))
        });

        let located_summary = located.as_ref().map(|loc| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(c.fg)
                        .truncate()
                        .child(shorten_home_path(&loc.path)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .truncate()
                        .child(source_label(loc.source)),
                )
        });

        let control_panel: AnyElement = if enabled {
            let disable_allowed = can_disable_aurelia(enabled, downloading);
            inner_box(cx)
                .min_w(rems(22.))
                .justify_between()
                .gap_3()
                .p_3()
                .child(
                    v_flex()
                        .w_full()
                        .gap_2p5()
                        .child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w(rems(12.))
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(c.fg)
                                                .child(t("manage.steam.aurelia.enable_toggle")),
                                        )
                                        .when_some(located.as_ref(), |col, loc| {
                                            col.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(c.muted)
                                                    .truncate()
                                                    .child(format!(
                                                        "{} · {}",
                                                        shorten_home_path(&loc.path),
                                                        source_label(loc.source)
                                                    )),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .flex_shrink_0()
                                        .when(located.is_none(), |row| {
                                            row.child(CapsuleBtn {
                                                icon: Some(IconName::Download),
                                                loading: downloading,
                                                disabled: downloading || !self.online || !offered,
                                                on_click: Some(Box::new(|_, window, cx| {
                                                    download_and_enable(window, cx)
                                                })),
                                                ..CapsuleBtn::outline(
                                                    "steam-redownload-aurelia",
                                                    if downloading {
                                                        t("manage.steam.aurelia.downloading")
                                                    } else {
                                                        t("manage.steam.aurelia.redownload_button")
                                                    },
                                                )
                                            })
                                        })
                                        .child(
                                            Switch::new("steam-use-aurelia-switch")
                                                .checked(true)
                                                .disabled(!disable_allowed)
                                                .on_click(|checked, window, cx| {
                                                    set_use_aurelia(*checked, window, cx);
                                                }),
                                        ),
                                ),
                        )
                        .children(progress_row),
                )
                .when(located.is_some(), |panel| {
                    let session_row = render_session_row(
                        &session,
                        self.online,
                        checking_session,
                        logging_out,
                        cx,
                    );
                    panel
                        .child(hairline(cx))
                        .child(session_row)
                        .child(hairline(cx))
                        .child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w(rems(14.))
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_medium()
                                                .text_color(c.fg)
                                                .child(t("manage.steam.aurelia.launch_title")),
                                        )
                                        .child(info_tip(
                                            "steam-aurelia-launch-tip",
                                            t("manage.steam.aurelia.launch_hint"),
                                            cx,
                                        )),
                                )
                                .child(
                                    Switch::new("steam-aurelia-launch-switch")
                                        .checked(launch_enabled)
                                        .on_click(|checked, _, cx| {
                                            set_aurelia_launch(*checked, cx)
                                        }),
                                ),
                        )
                })
                .into_any_element()
        } else {
            let ops_for_check = self.aurelia_ops.clone();
            let ops_for_label = self.aurelia_ops.clone();
            let enable_allowed = can_enable_aurelia(EnableGate {
                acknowledged: risk_acknowledged,
                downloading,
                has_binary: located.is_some(),
                online: self.online,
                offered,
            });
            let enable_btn = CapsuleBtn {
                icon: Some(if located.is_some() {
                    IconName::Check
                } else {
                    IconName::Download
                }),
                loading: downloading,
                disabled: !enable_allowed,
                on_click: Some(Box::new(|_, window, cx| enable_aurelia(window, cx))),
                ..CapsuleBtn::primary(
                    "steam-enable-aurelia",
                    if downloading {
                        t("manage.steam.aurelia.downloading")
                    } else {
                        t("manage.steam.aurelia.enable_button")
                    },
                )
            };

            inner_box(cx)
                .min_w(rems(22.))
                .justify_between()
                .gap_3()
                .p_3()
                .child(
                    v_flex()
                        .w_full()
                        .gap_2p5()
                        .child(
                            h_flex()
                                .w_full()
                                .items_start()
                                .gap_2p5()
                                .child(
                                    div().pt(px(1.)).child(
                                        Switch::new("steam-aurelia-risk-ack")
                                            .small()
                                            .checked(risk_acknowledged)
                                            .disabled(downloading)
                                            .on_click(move |checked: &bool, _, cx| {
                                                ops_for_check.update(cx, |s, cx| {
                                                    s.risk_acknowledged = *checked;
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                                )
                                .child(
                                    div()
                                        .id("steam-aurelia-risk-ack-label")
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .text_color(c.fg)
                                        .when(!downloading, |d| {
                                            d.cursor_pointer().on_click(move |_, _, cx| {
                                                ops_for_label.update(cx, |s, cx| {
                                                    s.risk_acknowledged = !s.risk_acknowledged;
                                                    cx.notify();
                                                });
                                            })
                                        })
                                        .child(t("manage.steam.aurelia.risk_ack")),
                                ),
                        )
                        .children(progress_row),
                )
                .child(hairline(cx))
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(located_summary.unwrap_or_else(|| v_flex().flex_1().min_w_0()))
                        .child(enable_btn),
                )
                .into_any_element()
        };

        card(cx)
            .id("steam-aurelia-section")
            .debug_selector(|| "steam-aurelia-section".into())
            .p_4()
            .gap_3p5()
            .child(Self::aurelia_header(
                badge,
                Self::aurelia_actions(enabled, downloading, has_custom_path, cx),
                cx,
            ))
            // Responsive 2-column Bento body: risk disclaimer beside controls.
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_3()
                    .child(disclaimer)
                    .child(control_panel),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "aurelia_tests.rs"]
mod tests;
