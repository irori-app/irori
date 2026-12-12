//! Unified Steam Launch Options sync state and top-header controls for Steam
//! games in [`GameSettingsView`].

use std::collections::BTreeSet;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use irori_core::Runner;
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchScope, merge_into_steam_line,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use crate::steam_launch::SteamLaunchSaved;
use crate::steam_launch_bar::{
    compose_for_ui_with_extras, flush_sidecars, save_to_steam_with_callback,
};
use crate::widgets::{CAPSULE_RADIUS, plain_tooltip};

use super::{GameSection, GameSettingsView};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum SteamLoadState {
    #[default]
    Loading,
    Ready(Option<String>),
    Unavailable,
}

#[derive(Debug, Clone, Default)]
pub(super) struct SteamSyncState {
    pub(super) extras: SteamGameLaunchExtras,
    pub(super) load: SteamLoadState,
    /// Tracks active DLL overrides seen during this session so uninstalling
    /// ReShade, OptiScaler, or a mod also strips its DLL from `WINEDLLOVERRIDES`.
    pub(super) seen_dll_overrides: BTreeSet<String>,
}

impl SteamSyncState {
    fn saved_line(&self) -> Option<&str> {
        match &self.load {
            SteamLoadState::Ready(line) => line.as_deref(),
            _ => None,
        }
    }

    fn update_extras(&mut self, mut next: SteamGameLaunchExtras) {
        for dll in &next.active_dll_overrides {
            self.seen_dll_overrides.insert(dll.to_ascii_lowercase());
        }
        let active: BTreeSet<String> = next
            .active_dll_overrides
            .iter()
            .map(|d| d.to_ascii_lowercase())
            .collect();
        for prev in &self.seen_dll_overrides {
            if !active.contains(prev)
                && !next
                    .inactive_dll_overrides
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(prev))
            {
                next.inactive_dll_overrides.push(prev.clone());
            }
        }
        self.extras = next;
    }
}

pub(super) fn show_steam_note(runner: Runner, section: GameSection, hud_supported: bool) -> bool {
    runner == Runner::Steam
        && !cfg!(target_os = "linux")
        && (section == GameSection::Launch
            || (matches!(
                section,
                GameSection::DisplayPerformance | GameSection::PerformanceHud
            ) && !hud_supported))
}

impl GameSettingsView {
    /// Wire Steam sync subscriptions and initial async loads when viewing a
    /// Steam game. No-op for non-Steam games.
    pub(super) fn init_steam_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.runner != Runner::Steam {
            return;
        }
        let settings_model = models(cx).settings.clone();
        self._subscriptions
            .push(cx.observe(&settings_model, |_, _, cx| cx.notify()));
        self._subscriptions.push(
            cx.observe_in(&self.mods_quick, window, |this, _, window, cx| {
                this.refresh_steam_extras(window, cx);
            }),
        );
        if let Some(panel) = self.form.read(cx).steam_launch_panel() {
            self._subscriptions.push(cx.subscribe(
                &panel,
                |this, _, event: &SteamLaunchSaved, cx| {
                    this.steam_sync.load = SteamLoadState::Ready(event.0.clone());
                    cx.notify();
                },
            ));
        }
        self.refresh_steam_sync(window, cx);
    }

    /// Reload both `localconfig.vdf` and Steam launch extras off the UI thread.
    pub(super) fn refresh_steam_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.runner != Runner::Steam {
            return;
        }
        let b = backend(cx);
        let id = self.id.clone();
        let steam = crate::stores::steam(cx);
        let app_id = id.app_name.to_string();
        let task = irori_ui::run(cx, async move {
            let extras = b.load_steam_launch_extras(&id).await;
            let saved = match steam {
                Some(store) => store.launch_options(&app_id).await.ok().map(|s| s.line),
                None => None,
            };
            Ok((extras, saved))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((extras, saved)) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.steam_sync.update_extras(extras);
                this.steam_sync.load = match saved {
                    Some(line) => SteamLoadState::Ready(line),
                    None => SteamLoadState::Unavailable,
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reload async Steam extras (ReShade, OptiScaler, Mod proxy DLLs) after
    /// graphics mod or mod list changes, also notifying `SteamLaunchPanel`.
    pub(super) fn refresh_steam_extras(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.runner != Runner::Steam {
            return;
        }
        if let Some(panel) = self.form.read(cx).steam_launch_panel() {
            panel.update(cx, |p, cx| p.reload_extras(window, cx));
        }
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { Ok(b.load_steam_launch_extras(&id).await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(extras) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.steam_sync.update_extras(extras);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Compact Steam Launch Options status capsule and direct `Save to Steam`
    /// CTA rendered in the top-right header bar of [`GameSettingsView`].
    pub(super) fn render_header_steam_controls(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.id.runner != Runner::Steam || crate::stores::steam(cx).is_none() {
            return None;
        }
        let scope = SteamLaunchScope::PerGame(self.id.clone());
        let comp = compose_for_ui_with_extras(&scope, &self.steam_sync.extras, cx);
        let saved_norm = self
            .steam_sync
            .saved_line()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let merged = merge_into_steam_line(saved_norm.as_deref(), &comp, &self.steam_sync.extras);
        let is_ready = matches!(self.steam_sync.load, SteamLoadState::Ready(_));
        let dirty = is_ready && merged != saved_norm;
        let synced = is_ready && !dirty;

        if comp.command.is_none() && !dirty {
            return None;
        }

        let (success, warning, muted_fg, fg, hover_bg, surface_bg) = {
            let th = cx.theme();
            (
                th.success,
                th.warning,
                th.muted_foreground,
                th.foreground,
                th.secondary,
                th.background,
            )
        };
        let hairline = hairline_color(cx);
        let count = comp.features.len();
        let status_label: SharedString = if dirty {
            if merged.is_none() || count == 0 {
                t("settings.steam_bar.sidebar_unsaved")
            } else {
                t_args(
                    "settings.steam_bar.sidebar_unsaved_count",
                    &[("count", &count.to_string())],
                )
            }
        } else if synced {
            t("settings.steam_bar.sidebar_synced")
        } else {
            t("settings.steam_bar.header_options")
        };

        let copy_cmd = if dirty {
            merged.clone()
        } else {
            saved_norm.clone()
        };
        let copy_tip = t("settings.hud.steam.copy");
        let copy_btn = copy_cmd.map(|cmd| {
            let comp_copy = comp.clone();
            let scope_copy = scope.clone();
            Button::new("header-steam-copy")
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::Copy)
                .tooltip(copy_tip)
                .on_click(move |_, window, cx| {
                    flush_sidecars(&comp_copy, &scope_copy, cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(cmd.clone()));
                    window.push_notification(
                        Notification::success(t("settings.hud.steam.copied")),
                        cx,
                    );
                })
        });

        let open_tip = t("settings.steam_bar.open_launch_tip");
        let pill_bg = if dirty {
            warning.opacity(0.12)
        } else {
            surface_bg.opacity(0.55)
        };
        let pill_border = if dirty {
            warning.opacity(0.45)
        } else {
            hairline
        };
        let dot_color = if dirty {
            Some(warning)
        } else if synced {
            Some(success)
        } else {
            None
        };

        let status_pill = h_flex()
            .items_center()
            .gap_1()
            .pl_2p5()
            .pr_1()
            .py_0p5()
            .rounded_full()
            .bg(pill_bg)
            .border_1()
            .border_color(pill_border)
            .child(
                h_flex()
                    .id("header-steam-open")
                    .items_center()
                    .gap_1p5()
                    .py_0p5()
                    .px_1()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg.opacity(0.65)))
                    .tooltip(move |window, cx| plain_tooltip(open_tip.clone(), window, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open(GameSection::Launch, window, cx);
                        if let Some(spec) = crate::registry::find("panel.steamLaunchOptions") {
                            this.form
                                .update(cx, |f, cx| f.reveal_field(spec, window, cx));
                        }
                    }))
                    .child(
                        StoreLogo::Steam
                            .icon()
                            .small()
                            .text_color(if dirty { warning } else { muted_fg })
                            .flex_shrink_0(),
                    )
                    .when_some(dot_color, |row, color| {
                        row.child(div().size(px(7.)).rounded_full().flex_shrink_0().bg(color))
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .whitespace_nowrap()
                            .text_color(if dirty { fg } else { muted_fg })
                            .child(status_label),
                    ),
            )
            .children(copy_btn);

        let save_btn = (dirty || (!is_ready && merged.is_some())).then(|| {
            let comp_save = comp.clone();
            let scope_save = scope.clone();
            let id_save = self.id.clone();
            let target_line = merged.clone();
            let weak = cx.entity().downgrade();
            let label = if target_line.is_some() {
                t("settings.steam_bar.save_to_steam")
            } else {
                t("settings.steam_bar.clear_irori")
            };
            Button::new("header-steam-save")
                .primary()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Check)
                .label(label)
                .on_click(move |_, window, cx| {
                    flush_sidecars(&comp_save, &scope_save, cx);
                    let weak_cb = weak.clone();
                    let on_saved = Arc::new(
                        move |saved: Option<String>,
                              window: &mut Window,
                              cx: &mut gpui_kit::App| {
                            let _ = weak_cb.update(cx, |this, cx| {
                                this.steam_sync.load = SteamLoadState::Ready(saved.clone());
                                if let Some(panel) = this.form.read(cx).steam_launch_panel() {
                                    panel.update(cx, |p, cx| p.sync_saved_line(saved, window, cx));
                                }
                                cx.notify();
                            });
                        },
                    );
                    save_to_steam_with_callback(
                        id_save.clone(),
                        target_line.clone(),
                        Some(on_saved),
                        window,
                        cx,
                    );
                })
        });

        Some(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .child(status_pill)
                .children(save_btn)
                .into_any_element(),
        )
    }

    /// Compact Steam Launch Options block pinned at the bottom of the left
    /// sidebar, mirroring the top-header sync state so it stays reachable from
    /// both regions.
    pub(super) fn render_sidebar_steam_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.id.runner != Runner::Steam || crate::stores::steam(cx).is_none() {
            return None;
        }
        let scope = SteamLaunchScope::PerGame(self.id.clone());
        let comp = compose_for_ui_with_extras(&scope, &self.steam_sync.extras, cx);
        let saved_norm = self
            .steam_sync
            .saved_line()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let merged = merge_into_steam_line(saved_norm.as_deref(), &comp, &self.steam_sync.extras);
        let is_ready = matches!(self.steam_sync.load, SteamLoadState::Ready(_));
        let dirty = is_ready && merged != saved_norm;
        let synced = is_ready && !dirty;

        if comp.command.is_none() && !dirty {
            return None;
        }

        let (success, warning, muted_fg, fg, hover_bg, surface_bg) = {
            let th = cx.theme();
            (
                th.success,
                th.warning,
                th.muted_foreground,
                th.foreground,
                th.secondary,
                th.background,
            )
        };
        let hairline = hairline_color(cx);
        let dot_color = if dirty {
            Some(warning)
        } else if synced {
            Some(success)
        } else {
            None
        };
        let count = comp.features.len();
        let status_label: SharedString = if dirty {
            if merged.is_none() || count == 0 {
                t("settings.steam_bar.sidebar_unsaved")
            } else {
                t_args(
                    "settings.steam_bar.sidebar_unsaved_count",
                    &[("count", &count.to_string())],
                )
            }
        } else if synced {
            t("settings.steam_bar.sidebar_synced")
        } else {
            t("settings.steam_bar.header_options")
        };

        let copy_cmd = if dirty {
            merged.clone()
        } else {
            saved_norm.clone()
        };
        let copy_tip = t("settings.hud.steam.copy");
        let copy_btn = copy_cmd.map(|cmd| {
            let comp_copy = comp.clone();
            let scope_copy = scope.clone();
            Button::new("sidebar-steam-copy")
                .ghost()
                .xsmall()
                .rounded_full()
                .icon(IconName::Copy)
                .tooltip(copy_tip)
                .on_click(move |_, window, cx| {
                    flush_sidecars(&comp_copy, &scope_copy, cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(cmd.clone()));
                    window.push_notification(
                        Notification::success(t("settings.hud.steam.copied")),
                        cx,
                    );
                })
        });

        let open_tip = t("settings.steam_bar.open_launch_tip");
        let header_row = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                h_flex()
                    .id("sidebar-steam-open")
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg.opacity(0.65)))
                    .tooltip(move |window, cx| plain_tooltip(open_tip.clone(), window, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open(GameSection::Launch, window, cx);
                        if let Some(spec) = crate::registry::find("panel.steamLaunchOptions") {
                            this.form
                                .update(cx, |f, cx| f.reveal_field(spec, window, cx));
                        }
                    }))
                    .child(
                        StoreLogo::Steam
                            .icon()
                            .small()
                            .text_color(if dirty { warning } else { muted_fg })
                            .flex_shrink_0(),
                    )
                    .when_some(dot_color, |row, color| {
                        row.child(div().size(px(7.)).rounded_full().flex_shrink_0().bg(color))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_medium()
                            .text_color(if dirty { fg } else { muted_fg })
                            .child(status_label),
                    ),
            )
            .children(copy_btn);

        let save_btn = (dirty || (!is_ready && merged.is_some())).then(|| {
            let comp_save = comp.clone();
            let scope_save = scope.clone();
            let id_save = self.id.clone();
            let target_line = merged.clone();
            let weak = cx.entity().downgrade();
            let label = if target_line.is_some() {
                t("settings.steam_bar.save_to_steam")
            } else {
                t("settings.steam_bar.clear_irori")
            };
            Button::new("sidebar-steam-save")
                .primary()
                .xsmall()
                .w_full()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Check)
                .label(label)
                .on_click(move |_, window, cx| {
                    flush_sidecars(&comp_save, &scope_save, cx);
                    let weak_cb = weak.clone();
                    let on_saved = Arc::new(
                        move |saved: Option<String>,
                              window: &mut Window,
                              cx: &mut gpui_kit::App| {
                            let _ = weak_cb.update(cx, |this, cx| {
                                this.steam_sync.load = SteamLoadState::Ready(saved.clone());
                                if let Some(panel) = this.form.read(cx).steam_launch_panel() {
                                    panel.update(cx, |p, cx| p.sync_saved_line(saved, window, cx));
                                }
                                cx.notify();
                            });
                        },
                    );
                    save_to_steam_with_callback(
                        id_save.clone(),
                        target_line.clone(),
                        Some(on_saved),
                        window,
                        cx,
                    );
                })
        });

        Some(
            v_flex()
                .w_full()
                .flex_shrink_0()
                .mt_1()
                .p_2()
                .gap_1p5()
                .rounded_xl()
                .bg(if dirty {
                    warning.opacity(0.10)
                } else {
                    surface_bg.opacity(0.55)
                })
                .border_1()
                .border_color(if dirty {
                    warning.opacity(0.45)
                } else {
                    hairline
                })
                .child(header_row)
                .when_some(save_btn, |col, btn| col.child(btn))
                .into_any_element(),
        )
    }
}
