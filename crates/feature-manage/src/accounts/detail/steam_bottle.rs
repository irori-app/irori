//! macOS Windows Steam bottle management card for `Stores > Steam`.
//!
//! Pure presentation models and visibility helpers compile on every OS so
//! Linux CI tests every logic path while rendering stays gated on
//! `cfg!(target_os = "macos")`.

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::{
    AppSettings, MacSteamBottleConfig, MacSteamBottleKind, OpContext, Runner, WineInstallation,
};
use irori_steam::DetectedBottle;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::common::{backend_op, card, info_tip, notify_error, notify_success};

use super::super::AccountsView;
use super::super::model::shorten_home_path;

/// One row displayed in the "Windows Steam bottle" card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BottleRowModel {
    pub name: String,
    pub kind_label: &'static str,
    pub runtime_label: Option<String>,
    pub path_text: String,
    pub games_count: Option<usize>,
    pub selected: bool,
    pub config: MacSteamBottleConfig,
}

/// Whether the macOS Windows Steam bottle card is shown on this host.
pub(crate) fn bottle_card_visible(is_macos: bool) -> bool {
    is_macos
}

/// Whether `a` and `b` refer to the same bottle prefix path (lexical compare so
/// UI rendering never blocks on filesystem syscalls).
fn same_prefix(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let expanded = irori_core::paths::expand_home(&p.to_string_lossy());
        let text = expanded.to_string_lossy();
        let trimmed = text.trim_end_matches(['/', '\\']);
        if trimmed.is_empty() && !text.is_empty() {
            "/".to_string()
        } else {
            trimmed.to_string()
        }
    };
    norm(a) == norm(b)
}

fn runtime_badge_for(kind: MacSteamBottleKind, wine_bin: Option<&Path>) -> Option<String> {
    if kind == MacSteamBottleKind::CrossOver {
        return None;
    }
    wine_bin.and_then(irori_steam::bottle::runtime_display_name)
}

/// Build the displayed bottle rows from auto-detected bottles plus any active
/// custom bottle configuration not already listed.
pub(crate) fn build_bottle_rows(
    detected: &[DetectedBottle],
    active: Option<&MacSteamBottleConfig>,
) -> Vec<BottleRowModel> {
    let active_cfg = active.filter(|c| c.is_active());
    let mut rows: Vec<BottleRowModel> = detected
        .iter()
        .map(|bottle| {
            let selected =
                active_cfg.is_some_and(|a| same_prefix(&a.prefix_path, &bottle.prefix_path));
            BottleRowModel {
                name: bottle.name.clone(),
                kind_label: bottle.kind.label(),
                runtime_label: runtime_badge_for(bottle.kind, bottle.wine_bin.as_deref()),
                path_text: shorten_home_path(&bottle.prefix_path),
                games_count: Some(bottle.installed_games),
                selected,
                config: bottle.to_config(),
            }
        })
        .collect();

    if let Some(cfg) = active_cfg
        && !rows.iter().any(|r| r.selected)
    {
        rows.insert(
            0,
            BottleRowModel {
                name: cfg.display_label(),
                kind_label: cfg.kind.label(),
                runtime_label: runtime_badge_for(cfg.kind, cfg.wine_bin.as_deref()),
                path_text: shorten_home_path(&cfg.expanded_prefix_path()),
                games_count: None,
                selected: true,
                config: cfg.clone(),
            },
        );
    }

    rows
}

/// Human-readable count of installed games inside a detected bottle.
pub(crate) fn bottle_games_label(count: usize) -> SharedString {
    match count {
        0 => t("manage.steam_bottle.games_zero"),
        1 => t("manage.steam_bottle.games_one"),
        n => t_args(
            "manage.steam_bottle.games_other",
            &[("count", &n.to_string())],
        ),
    }
}

impl AccountsView {
    /// Detect CrossOver, Whisky, and managed Windows Steam bottles off the UI thread.
    pub(crate) fn probe_steam_bottles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(steam) = crate::steam_library::steam_store(cx) else {
            return;
        };
        let task = irori_ui::run(cx, async move { Ok(steam.detect_mac_bottles().await) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(bottles) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.steam_bottles = bottles;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 1-click select a detected Windows Steam bottle and refresh the Steam library.
    fn select_steam_bottle(
        &mut self,
        config: MacSteamBottleConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = config.display_label();
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.mac_steam_bottle = Some(config));
            let b_refresh = b.clone();
            b.spawn(async move {
                let _ = b_refresh.refresh_store(Runner::Steam, false).await;
            });
        });
        notify_success(
            t_args("manage.steam_bottle.selected_notice", &[("name", &label)]),
            window,
            cx,
        );
    }

    /// Clear the configured Windows Steam bottle (leaving native Steam untouched).
    fn clear_steam_bottle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.mac_steam_bottle = None);
            let b_refresh = b.clone();
            b.spawn(async move {
                let _ = b_refresh.refresh_store(Runner::Steam, false).await;
            });
        });
        notify_success(t("manage.steam_bottle.cleared_notice"), window, cx);
    }

    /// Open the dialog to create a managed Steam prefix with a chosen Wine
    /// runtime and optional folder name.
    fn open_create_managed_steam_bottle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.steam_bottle_creating {
            return;
        }
        let owner = cx.entity().downgrade();
        let online = self.online;
        super::steam_bottle_create::open_create_steam_bottle_dialog(owner, online, window, cx);
    }

    /// Explicit action: download `SteamSetup.exe` and install Windows Steam
    /// into an Irori-managed prefix using the chosen runtime and optional name.
    pub(super) fn start_create_managed_steam_bottle(
        &mut self,
        custom_wine: Option<WineInstallation>,
        prefix_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.steam_bottle_creating {
            return;
        }
        let Some(steam) = crate::steam_library::steam_store(cx) else {
            return;
        };
        self.steam_bottle_creating = true;
        cx.notify();

        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            let config = steam
                .create_managed_mac_bottle_with(custom_wine, prefix_name, &OpContext::detached())
                .await?;
            b.settings
                .update_app(|s| s.mac_steam_bottle = Some(config.clone()));
            let _ = b.refresh_store(Runner::Steam, false).await;
            let bottles = steam.detect_mac_bottles().await;
            Ok(bottles)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.steam_bottle_creating = false;
                match result {
                    Ok(bottles) => {
                        this.steam_bottles = bottles;
                        notify_success(t("manage.steam_bottle.created_notice"), window, cx);
                    }
                    Err(e) => {
                        notify_error(t("manage.steam_bottle.create_failed"), &e, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 1-click open Windows Steam inside the configured bottle.
    fn open_steam_bottle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.steam_bottle_opening {
            return;
        }
        let Some(steam) = crate::steam_library::steam_store(cx) else {
            return;
        };
        self.steam_bottle_opening = true;
        cx.notify();
        let task = irori_ui::run(cx, async move { steam.open_mac_bottle_steam().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.steam_bottle_opening = false;
                if let Err(e) = result {
                    notify_error(t("manage.steam_bottle.open_failed"), &e, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Force-stop every Wine process inside the configured Windows Steam bottle
    /// (`wineserver -k`), never touching native macOS Steam.
    fn kill_steam_bottle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.steam_bottle_killing {
            return;
        }
        let Some(steam) = crate::steam_library::steam_store(cx) else {
            return;
        };
        self.steam_bottle_killing = true;
        cx.notify();
        let task = irori_ui::run(cx, async move { steam.kill_mac_bottle().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.steam_bottle_killing = false;
                match result {
                    Ok(()) => {
                        notify_success(t("manage.steam_bottle.killed_notice"), window, cx);
                    }
                    Err(e) => {
                        notify_error(t("manage.steam_bottle.kill_failed"), &e, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Render the macOS "Windows Steam bottle" card in `Stores > Steam`.
    pub(super) fn render_steam_bottle_card(
        &self,
        app: &AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, radius, bg, info_color, success_color, primary_color, muted_bg) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.radius,
                theme.background,
                theme.info,
                theme.success,
                theme.primary,
                theme.muted.opacity(0.45),
            )
        };
        let success_fg = legible(
            success_color,
            &[bg, cx.theme().secondary],
            TEXT_CONTRAST,
            cx,
        );
        let border = hairline_color(cx);
        let active = app.mac_steam_bottle.as_ref().filter(|b| b.is_active());
        let has_active = active.is_some();
        let rows = build_bottle_rows(&self.steam_bottles, active);
        let creating = self.steam_bottle_creating;
        let opening = self.steam_bottle_opening;
        let killing = self.steam_bottle_killing;

        let open_btn = has_active.then(|| {
            Button::new("steam-bottle-open")
                .debug_selector(|| "steam-bottle-open".into())
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::ExternalLink)
                .label(t("manage.steam_bottle.open"))
                .loading(opening)
                .disabled(opening || creating || killing)
                .on_click(cx.listener(|this, _, window, cx| this.open_steam_bottle(window, cx)))
        });

        let kill_btn = has_active.then(|| {
            Button::new("steam-bottle-kill")
                .debug_selector(|| "steam-bottle-kill".into())
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::X)
                .label(t("manage.steam_bottle.kill"))
                .loading(killing)
                .disabled(killing || creating)
                .on_click(cx.listener(|this, _, window, cx| this.kill_steam_bottle(window, cx)))
        });

        let create_btn = {
            let btn = Button::new("steam-bottle-create")
                .debug_selector(|| "steam-bottle-create".into())
                .small()
                .rounded_full()
                .icon(IconName::Plus)
                .label(t("manage.steam_bottle.create_managed"))
                .loading(creating)
                .disabled(!self.online || creating)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_create_managed_steam_bottle(window, cx)
                }));
            if has_active {
                btn.outline()
            } else {
                btn.primary()
            }
        };

        let rescan_btn = Button::new("steam-bottle-rescan")
            .debug_selector(|| "steam-bottle-rescan".into())
            .small()
            .ghost()
            .rounded_full()
            .icon(IconName::RefreshCw)
            .label(t("manage.steam_bottle.rescan"))
            .disabled(creating)
            .on_click(cx.listener(|this, _, window, cx| this.probe_steam_bottles(window, cx)));

        let body: AnyElement = if rows.is_empty() {
            div()
                .px_3()
                .py_3()
                .rounded(radius)
                .bg(bg)
                .border_1()
                .border_color(border)
                .text_xs()
                .text_color(muted)
                .child(t("manage.steam_bottle.empty"))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_2()
                .children(rows.into_iter().enumerate().map(|(ix, row)| {
                    let selected = row.selected;
                    let cfg = row.config;
                    let action: AnyElement = if selected {
                        h_flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(success_color.opacity(0.16))
                                    .border_1()
                                    .border_color(success_color.opacity(0.45))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(success_fg)
                                    .child(t("manage.steam_bottle.active")),
                            )
                            .child(
                                Button::new(ElementId::Name(
                                    format!("steam-bottle-clear-{ix}").into(),
                                ))
                                .small()
                                .ghost()
                                .rounded_full()
                                .label(t("manage.steam_bottle.clear"))
                                .disabled(creating)
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.clear_steam_bottle(window, cx),
                                )),
                            )
                            .into_any_element()
                    } else {
                        Button::new(ElementId::Name(format!("steam-bottle-select-{ix}").into()))
                            .small()
                            .outline()
                            .rounded_full()
                            .label(t("manage.steam_bottle.select"))
                            .disabled(creating)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_steam_bottle(cfg.clone(), window, cx)
                            }))
                            .into_any_element()
                    };

                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3p5()
                        .py_2p5()
                        .rounded(radius)
                        .bg(bg)
                        .border_1()
                        .border_color(if selected {
                            success_color.opacity(0.4)
                        } else {
                            border
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(rems(14.))
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_medium()
                                                .truncate()
                                                .child(row.name),
                                        )
                                        .child(
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(muted_bg)
                                                .text_xs()
                                                .text_color(muted)
                                                .child(row.kind_label),
                                        )
                                        .when_some(row.runtime_label, |r, rt| {
                                            r.child(
                                                div()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(muted_bg)
                                                    .text_xs()
                                                    .text_color(muted)
                                                    .child(rt),
                                            )
                                        })
                                        .when_some(row.games_count, |r, count| {
                                            r.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(info_color)
                                                    .child(bottle_games_label(count)),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .truncate()
                                        .child(row.path_text),
                                ),
                        )
                        .child(action)
                }))
                .into_any_element()
        };

        card(cx)
            .id("steam-bottle-card")
            .debug_selector(|| "steam-bottle-card".into())
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(icon_halo(IconName::Package, primary_color, rems(1.5), cx))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
                                    .child(t("manage.steam_bottle.title")),
                            )
                            .child(info_tip(
                                "steam-bottle-tip",
                                t("manage.steam_bottle.tip"),
                                cx,
                            )),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .children(open_btn)
                            .children(kill_btn)
                            .child(create_btn)
                            .child(rescan_btn),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use irori_core::{MacSteamBottleConfig, MacSteamBottleKind};
    use irori_steam::DetectedBottle;

    use super::*;

    fn sample_detected(name: &str, kind: MacSteamBottleKind, games: usize) -> DetectedBottle {
        let prefix = PathBuf::from(format!("/tmp/bottles/{name}"));
        DetectedBottle {
            kind,
            name: name.to_string(),
            steam_dir: prefix.join("drive_c/Program Files (x86)/Steam"),
            steam_exe: prefix.join("drive_c/Program Files (x86)/Steam/steam.exe"),
            prefix_path: prefix,
            wine_bin: None,
            installed_games: games,
        }
    }

    #[test]
    fn builds_rows_marking_active_bottle_and_retaining_custom_selection() {
        let detected = vec![
            sample_detected("SteamCX", MacSteamBottleKind::CrossOver, 3),
            sample_detected("WhiskySteam", MacSteamBottleKind::Whisky, 0),
        ];

        // No active bottle yet.
        let none_active = build_bottle_rows(&detected, None);
        assert_eq!(none_active.len(), 2);
        assert!(none_active.iter().all(|r| !r.selected));

        // Selecting a detected bottle marks it active without duplicating it.
        let active_cx = detected[0].to_config();
        let with_cx = build_bottle_rows(&detected, Some(&active_cx));
        assert_eq!(with_cx.len(), 2);
        assert!(with_cx[0].selected);
        assert_eq!(with_cx[0].runtime_label, None);
        assert!(!with_cx[1].selected);

        // Managed bottles surface their inferred Wine runtime name.
        let mut managed = sample_detected("Steam-Sikarugir", MacSteamBottleKind::Managed, 1);
        managed.wine_bin = Some(PathBuf::from(
            "/tools/wine/WS12WineSikarugir11.0_1/bin/wine",
        ));
        let managed_rows = build_bottle_rows(&[managed], None);
        assert_eq!(
            managed_rows[0].runtime_label.as_deref(),
            Some("WS12WineSikarugir11.0_1")
        );

        // An active custom bottle not in the detected list appears first as selected.
        let custom = MacSteamBottleConfig {
            kind: MacSteamBottleKind::Custom,
            bottle_name: Some("ExternalSteam".into()),
            prefix_path: PathBuf::from("/Volumes/SSD/CustomSteam"),
            wine_bin: None,
            enabled: true,
        };
        let with_custom = build_bottle_rows(&detected, Some(&custom));
        assert_eq!(with_custom.len(), 3);
        assert!(with_custom[0].selected);
        assert_eq!(with_custom[0].name, "ExternalSteam");
        assert_eq!(with_custom[0].kind_label, "Custom");
        assert!(!with_custom[1].selected);
    }

    #[test]
    fn visibility_and_game_count_labels_work_offline() {
        crate::i18n::register();
        assert!(bottle_card_visible(true));
        assert!(!bottle_card_visible(false));
        assert_eq!(bottle_games_label(0), "No installed games yet");
        assert_eq!(bottle_games_label(1), "1 installed game");
        assert_eq!(bottle_games_label(5), "5 installed games");
    }
}
