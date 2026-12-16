//! RomM self-hosted library source rail row and Obsidian Studio detail canvas
//! for the Stores Hub.
//!
//! All network, secret-sealing, and disk mutations run off the UI thread via
//! `irori_ui::run` or `crate::common::backend_op`; `Render::render` reads only
//! pure in-memory snapshots (`EmulationStore::romm_status()` and `AppSettings`).

mod connection;
mod platform_options;
mod sections;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use gpui_kit::component::IndexPath;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use irori_emulation::{RommConnectInput, RommError, RommPlatformConfig, RommStatusSnapshot};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{LanguageStamp, t, t_args};
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hover_wash;

use crate::common::{backend_op, card, notify_error, notify_success};

use super::AccountsView;
use super::model::{SourceSelection, romm_token_expired};
use super::rail::rail_icon_halo;

/// Searchable dropdown option mapping a RomM platform to an Irori system.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SystemChoice {
    pub(super) value: SharedString,
    pub(super) title: SharedString,
}

impl SelectItem for SystemChoice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

/// Pending TLS trust confirmation surfaced by a failed `connect_romm` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PendingTls {
    Untrusted { sha256: String },
    Changed { expected: String, actual: String },
}

fn find_romm_error(err: &anyhow::Error) -> Option<&RommError> {
    err.chain()
        .find_map(|cause| cause.downcast_ref::<RommError>())
}

impl AccountsView {
    /// Render the left-rail row for RomM under Connected or Available.
    pub(super) fn render_romm_rail_row(
        &self,
        status: &RommStatusSnapshot,
        connected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_selected = self.selected == Some(SourceSelection::Romm);
        let expired = romm_token_expired(status);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.primary;

        let status_dot = if expired {
            Some(theme.warning)
        } else if connected {
            Some(theme.success)
        } else {
            None
        };
        let row_bg = if is_selected {
            accent.opacity(0.16)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.22)
        } else {
            hover_wash(cx)
        };
        let row_border = if is_selected {
            accent.opacity(0.55)
        } else {
            gpui_kit::transparent_black()
        };
        let active_fg = legible(
            accent,
            &[theme.group_box, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let label_fg = if is_selected {
            active_fg
        } else {
            theme.foreground
        };
        let halo_tone = (connected || is_selected).then_some(theme.info);

        h_flex()
            .id("account-romm")
            .debug_selector(|| "account-romm".into())
            .keyboard_focusable(cx)
            .w_full()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_full()
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(|this, _, _, cx| {
                this.select_source(SourceSelection::Romm, cx);
            }))
            .child(rail_icon_halo(StoreLogo::Romm.icon(), halo_tone, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected, |d| d.font_semibold())
                    .when(!is_selected && connected, |d| d.font_medium())
                    .text_color(label_fg)
                    .truncate()
                    .child(t("manage.romm.name")),
            )
            .when_some(status_dot, |row, dot| {
                row.child(div().w_1p5().h_1p5().rounded_full().bg(dot).flex_shrink_0())
            })
            .when(connected && status.synced_games > 0, |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(if is_selected { active_fg } else { muted })
                        .flex_shrink_0()
                        .child(status.synced_games.to_string()),
                )
            })
            .into_any_element()
    }
}

type SystemSelectState = Entity<SelectState<SearchableVec<SystemChoice>>>;
type PlatformSelectEntry = (Option<String>, SystemSelectState, Subscription);

/// Right-hand detail canvas for the opt-in RomM self-hosted library source.
pub(super) struct RommDetailPanel {
    pub(super) url_input: Entity<InputState>,
    pub(super) token_input: Entity<InputState>,
    pub(super) platform_selects: HashMap<u64, PlatformSelectEntry>,
    /// Platform rows whose options panel is open.
    pub(super) expanded_platforms: HashSet<u64>,
    language: LanguageStamp,
    pub(super) connecting: bool,
    pub(super) syncing: bool,
    pub(super) disconnecting: bool,
    pub(super) restoring_excluded: bool,
    pub(super) editing_credentials: bool,
    pub(super) pending_tls: Option<PendingTls>,
    pub(super) pending_insecure_remote: bool,
    pub(super) inline_error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl RommDetailPanel {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_url = crate::emulation_store(cx)
            .map(|s| s.romm_status().server_url)
            .unwrap_or_default();
        let url_input = cx.new(|cx| {
            let mut input =
                InputState::new(window, cx).placeholder(t("manage.romm.url_placeholder"));
            if !initial_url.is_empty() {
                input = input.default_value(initial_url);
            }
            input
        });
        let token_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.romm.token_placeholder"))
                .masked(true)
        });
        let m = models(cx).clone();
        let subscriptions = vec![
            cx.observe(&m.settings, |_, _, cx| cx.notify()),
            cx.observe(&m.library, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &url_input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.clear_pending_prompts(cx),
                    InputEvent::PressEnter { .. } => this.connect(None, false, window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &token_input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.clear_pending_prompts(cx),
                    InputEvent::PressEnter { .. } => this.connect(None, false, window, cx),
                    _ => {}
                },
            ),
        ];
        Self {
            url_input,
            token_input,
            platform_selects: HashMap::new(),
            expanded_platforms: HashSet::new(),
            language: LanguageStamp::new(),
            connecting: false,
            syncing: false,
            disconnecting: false,
            restoring_excluded: false,
            editing_credentials: false,
            pending_tls: None,
            pending_insecure_remote: false,
            inline_error: None,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn clear_pending_prompts(&mut self, cx: &mut Context<Self>) {
        if self.pending_tls.is_some() || self.pending_insecure_remote || self.inline_error.is_some()
        {
            self.pending_tls = None;
            self.pending_insecure_remote = false;
            self.inline_error = None;
            cx.notify();
        }
    }

    pub(super) fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let emu = crate::emulation_store(cx);
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.romm = enabled);
            if let Some(emu) = emu {
                emu.reload_romm_visibility();
            }
        });
        cx.notify();
    }

    pub(super) fn connect(
        &mut self,
        pinned_cert_sha256: Option<String>,
        allow_insecure_remote: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.connecting {
            return;
        }
        let server_url = self.url_input.read(cx).value().trim().to_string();
        let api_token = self.token_input.read(cx).value().trim().to_string();
        if server_url.is_empty() || api_token.is_empty() {
            self.inline_error = Some(t("manage.romm.error.missing_fields"));
            cx.notify();
            return;
        }
        let Some(emu) = crate::emulation_store(cx) else {
            return;
        };
        self.connecting = true;
        self.pending_tls = None;
        self.pending_insecure_remote = false;
        self.inline_error = None;
        cx.notify();

        let input = RommConnectInput {
            server_url,
            api_token,
            pinned_cert_sha256,
            allow_insecure_remote,
        };
        let task = irori_ui::run(cx, async move { emu.connect_romm(input).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.connecting = false;
                match result {
                    Ok(snapshot) => {
                        this.token_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.url_input.update(cx, |s, cx| {
                            s.set_value(snapshot.server_url.clone(), window, cx)
                        });
                        this.editing_credentials = false;
                        this.pending_tls = None;
                        this.pending_insecure_remote = false;
                        this.inline_error = None;
                        let msg = if snapshot.username.trim().is_empty() {
                            t("manage.romm.connected_notice_plain")
                        } else {
                            t_args(
                                "manage.romm.connected_notice",
                                &[("user", snapshot.username.trim())],
                            )
                        };
                        notify_success(msg, window, cx);
                    }
                    Err(err) => match find_romm_error(&err) {
                        Some(RommError::UntrustedCertificate { sha256 }) => {
                            this.pending_tls = Some(PendingTls::Untrusted {
                                sha256: sha256.clone(),
                            });
                        }
                        Some(RommError::CertificateChanged { expected, actual }) => {
                            this.pending_tls = Some(PendingTls::Changed {
                                expected: expected.clone(),
                                actual: actual.clone(),
                            });
                        }
                        Some(RommError::InsecureRemoteUrl) => {
                            this.pending_insecure_remote = true;
                        }
                        Some(RommError::Unauthorized) => {
                            this.inline_error = Some(t("manage.romm.error.unauthorized"));
                            notify_error(t("manage.romm.connect_failed"), &err, window, cx);
                        }
                        Some(RommError::Forbidden) => {
                            this.inline_error = Some(t("manage.romm.error.forbidden"));
                            notify_error(t("manage.romm.connect_failed"), &err, window, cx);
                        }
                        _ => {
                            this.inline_error = Some(format!("{err:#}").into());
                            notify_error(t("manage.romm.connect_failed"), &err, window, cx);
                        }
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn confirm_disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            alert
                .confirm()
                .title(t("manage.romm.disconnect_confirm.title"))
                .description(t("manage.romm.disconnect_confirm.description"))
                .ok_text(t("manage.accounts.disconnect"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let view = view.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = view.update(cx, |this, cx| this.disconnect(window, cx));
                    });
                    true
                })
        });
    }

    fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disconnecting {
            return;
        }
        let Some(emu) = crate::emulation_store(cx) else {
            return;
        };
        self.disconnecting = true;
        cx.notify();
        let task = irori_ui::run(cx, async move { emu.disconnect_romm().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.disconnecting = false;
                match result {
                    Ok(()) => {
                        this.editing_credentials = false;
                        this.pending_tls = None;
                        this.pending_insecure_remote = false;
                        this.inline_error = None;
                        this.platform_selects.clear();
                        this.expanded_platforms.clear();
                        this.token_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        notify_success(t("manage.romm.disconnected_notice"), window, cx);
                    }
                    Err(err) => {
                        notify_error(t("manage.romm.disconnect_failed"), &err, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.syncing {
            return;
        }
        let Some(emu) = crate::emulation_store(cx) else {
            return;
        };
        self.syncing = true;
        cx.notify();
        let task = irori_ui::run(cx, async move { emu.sync_romm().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.syncing = false;
                match result {
                    Ok(report) => {
                        let msg = if report.games == 1 {
                            t("manage.romm.synced_one")
                        } else {
                            t_args(
                                "manage.romm.synced_other",
                                &[("count", &report.games.to_string())],
                            )
                        };
                        notify_success(msg, window, cx);
                    }
                    Err(err) => {
                        notify_error(t("manage.romm.sync_failed"), &err, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn restore_excluded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.restoring_excluded {
            return;
        }
        let Some(emu) = crate::emulation_store(cx) else {
            return;
        };
        self.restoring_excluded = true;
        cx.notify();
        let task = irori_ui::run(cx, async move { emu.restore_romm_excluded().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.restoring_excluded = false;
                match result {
                    Ok(count) => {
                        let msg = if count == 1 {
                            t("manage.romm.restored_one")
                        } else {
                            t_args(
                                "manage.romm.restored_other",
                                &[("count", &count.to_string())],
                            )
                        };
                        notify_success(msg, window, cx);
                    }
                    Err(err) => {
                        notify_error(t("manage.romm.restore_failed"), &err, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn pick_download_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.romm.folder.prompt")),
        });
        cx.spawn_in(window, async move |_this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let folder_str = folder.to_string_lossy().into_owned();
            let _ = cx.update(|_, cx| {
                backend_op(cx, move |b| {
                    b.settings
                        .update_app(|s| s.romm_download_folder = folder_str.clone());
                });
            });
        })
        .detach();
    }

    pub(super) fn reset_download_folder(&mut self, cx: &mut Context<Self>) {
        backend_op(cx, |b| {
            b.settings.update_app(|s| s.romm_download_folder.clear());
        });
    }

    pub(super) fn update_platform(
        &mut self,
        platform_id: u64,
        mutate: impl FnOnce(&mut RommPlatformConfig),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(emu) = crate::emulation_store(cx) else {
            return;
        };
        let mut platforms = emu.romm_status().platforms;
        let Some(target) = platforms.iter_mut().find(|p| p.platform_id == platform_id) else {
            return;
        };
        mutate(target);
        let task = irori_ui::run(
            cx,
            async move { emu.update_romm_platforms(platforms).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |_, window, cx| {
                if let Err(err) = result {
                    notify_error(t("manage.romm.platforms.save_failed"), &err, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn ensure_platform_select(
        &mut self,
        platform: &RommPlatformConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SystemSelectState {
        if let Some((cached_sys, select, _)) = self.platform_selects.get(&platform.platform_id)
            && *cached_sys == platform.system_id
        {
            return select.clone();
        }
        let items = sections::system_choices();
        let selected_val = platform.system_id.as_deref().unwrap_or("");
        let selected_ix = items
            .iter()
            .position(|c| c.value.as_ref() == selected_val)
            .map(|r| IndexPath::default().row(r))
            .or_else(|| Some(IndexPath::default().row(0)));
        let select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(items), selected_ix, window, cx).searchable(true)
        });
        let pid = platform.platform_id;
        let sub = cx.subscribe_in(
            &select,
            window,
            move |this, _, event: &SelectEvent<SearchableVec<SystemChoice>>, window, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                let next = (!value.is_empty()).then(|| value.to_string());
                this.update_platform(pid, |p| p.system_id = next, window, cx);
            },
        );
        self.platform_selects
            .insert(pid, (platform.system_id.clone(), select.clone(), sub));
        select
    }
}

impl Render for RommDetailPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            self.platform_selects.clear();
            cx.defer_in(window, |this, window, cx| {
                this.url_input.update(cx, |s, cx| {
                    s.set_placeholder(t("manage.romm.url_placeholder"), window, cx)
                });
                this.token_input.update(cx, |s, cx| {
                    s.set_placeholder(t("manage.romm.token_placeholder"), window, cx)
                });
            });
        }

        let app = models(cx).settings.read(cx).app.clone();
        let status = crate::emulation_store(cx)
            .map(|s| s.romm_status())
            .unwrap_or_default();
        let expired = romm_token_expired(&status);
        let hero = self.render_hero(app.romm, &status, expired, cx);

        if !app.romm {
            let muted = cx.theme().muted_foreground;
            return v_flex()
                .id("romm-detail-panel")
                .debug_selector(|| "romm-detail-panel".into())
                .w_full()
                .max_w(rems(48.0))
                .gap_4()
                .pb_4()
                .child(hero)
                .child(
                    card(cx).p_4().child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(t("manage.romm.turned_off")),
                    ),
                )
                .into_any_element();
        }

        let connection_card = self.render_connection_card(&status, expired, window, cx);
        let folder_card = self.render_download_folder_card(&app, cx);
        let platforms_card = status
            .connected
            .then(|| self.render_platforms_card(&status.platforms, window, cx));

        v_flex()
            .id("romm-detail-panel")
            .debug_selector(|| "romm-detail-panel".into())
            .w_full()
            .max_w(rems(48.0))
            .gap_4()
            .pb_4()
            .child(hero)
            .child(connection_card)
            .child(folder_card)
            .children(platforms_card)
            .into_any_element()
    }
}
