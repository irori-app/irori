//! Hero header, ROM download folder card, and platform system-mapping list
//! for [`super::RommDetailPanel`].

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_engines::systems::{self, System};
use irori_ui::components::{CapsuleBtn, Pill, RowClickFn, StoreLogo, divided_stack};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::{RommPlatformConfig, RommStatusSnapshot};
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::surface::hairline_color;
use irori_ui::theme::UiColors;

use crate::common::{capsule_select, card, plain_tooltip};

use super::super::model::{StatusTone, shorten_home_path, status_pill};
use super::super::widgets::{
    FolderCardProps, SourceHeroSpec, card_header, card_title, render_folder_card,
    render_source_hero, tip_wrap,
};
use super::{RommDetailPanel, SystemChoice};

/// Stored in place of a system for platforms holding PC games, which are
/// installed as such instead of being emulated (`irori-emulation`).
pub(super) const PC_GAMES: &str = "windows";

pub(super) fn system_choices() -> Vec<SystemChoice> {
    let mut items = Vec::with_capacity(systems::all().len() + 2);
    items.push(SystemChoice {
        value: SharedString::new_static(""),
        title: t("manage.romm.platforms.unmapped"),
    });
    items.push(SystemChoice {
        value: SharedString::new_static(PC_GAMES),
        title: t("manage.romm.platforms.pc_games"),
    });
    let mut all_sys: Vec<&'static System> = systems::all().iter().collect();
    irori_core::util::sort_by_key(&mut all_sys, |s| s.name.to_lowercase());
    for sys in all_sys {
        items.push(SystemChoice {
            value: SharedString::from(sys.id.clone()),
            title: SharedString::from(sys.name.clone()),
        });
    }
    items
}

fn format_last_synced(raw: Option<&str>) -> SharedString {
    let Some(ts) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return t("manage.romm.never_synced");
    };
    let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts) else {
        return t("manage.romm.never_synced");
    };
    let then = u64::try_from(dt.timestamp().max(0)).unwrap_or(0);
    irori_ui::format::relative_time(then, irori_core::util::unix_now())
}

impl RommDetailPanel {
    pub(super) fn render_hero(
        &self,
        enabled: bool,
        status: &RommStatusSnapshot,
        expired: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state_pill = if !enabled {
            status_pill(t("manage.accounts.state.turned_off"), StatusTone::Muted, cx)
        } else if expired {
            status_pill(t("manage.romm.state.expired"), StatusTone::Warning, cx)
        } else if status.connected {
            status_pill(t("manage.romm.state.connected"), StatusTone::Connected, cx)
        } else {
            status_pill(
                t("manage.accounts.state.disconnected"),
                StatusTone::Muted,
                cx,
            )
        };

        let primary_cta: AnyElement = if !enabled {
            CapsuleBtn {
                debug_id: Some("romm-turn-on".into()),
                size: Size::Medium,
                on_click: Some(Box::new(
                    cx.listener(|this, _, _, cx| this.set_enabled(true, cx)),
                )),
                ..CapsuleBtn::primary("romm-turn-on", t("manage.accounts.turn_on"))
            }
            .into_any_element()
        } else if status.connected {
            CapsuleBtn {
                debug_id: Some("romm-disconnect".into()),
                size: Size::Medium,
                icon: Some(IconName::Unlink),
                loading: self.disconnecting,
                disabled: self.disconnecting,
                on_click: Some(Box::new(
                    cx.listener(|this, _, window, cx| this.confirm_disconnect(window, cx)),
                )),
                ..CapsuleBtn::ghost("romm-disconnect", t("manage.accounts.disconnect"))
            }
            .into_any_element()
        } else {
            CapsuleBtn {
                debug_id: Some("romm-connect-hero".into()),
                size: Size::Medium,
                icon: Some(IconName::Link),
                loading: self.connecting,
                disabled: self.connecting,
                on_click: Some(Box::new(cx.listener(|this, _, window, cx| {
                    this.connect(None, false, window, cx);
                }))),
                ..CapsuleBtn::primary("romm-connect-hero", t("manage.accounts.connect"))
            }
            .into_any_element()
        };

        let mut actions = vec![primary_cta];
        if enabled {
            actions.push(tip_wrap(
                "romm-turn-off-tip".into(),
                t("manage.accounts.turn_off_tooltip"),
                CapsuleBtn {
                    debug_id: Some("romm-turn-off".into()),
                    icon: Some(IconName::PowerOff),
                    on_click: Some(Box::new(
                        cx.listener(|this, _, _, cx| this.set_enabled(false, cx)),
                    )),
                    ..CapsuleBtn::ghost("romm-turn-off", t("manage.accounts.turn_off"))
                }
                .into_any_element(),
            ));
        }

        let kpi_cells = (enabled && status.connected).then(|| {
            let enabled_platforms = status.platforms.iter().filter(|p| p.enabled).count();
            vec![
                (
                    status.synced_games.to_string().into(),
                    t("manage.accounts.kpi.games"),
                ),
                (
                    status.installed_games.to_string().into(),
                    t("manage.accounts.kpi.installed"),
                ),
                (
                    format!("{enabled_platforms}/{}", status.platforms.len()).into(),
                    t("manage.romm.kpi.platforms"),
                ),
                (
                    format_last_synced(status.last_synced_at.as_deref()),
                    t("manage.romm.kpi.last_synced"),
                ),
            ]
        });

        let (backdrop, caption) = super::super::activity_layers(
            StoreLogo::Romm.icon(),
            cx.theme().info,
            self.recent.as_ref().filter(|_| enabled && status.connected),
            cx,
        );
        render_source_hero(
            SourceHeroSpec {
                id: "romm-detail-hero".into(),
                debug_id: "romm-detail-hero".into(),
                icon: StoreLogo::Romm.icon(),
                title: t("manage.romm.name"),
                accent: cx.theme().info,
                is_connected: enabled && status.connected,
                state_pill: state_pill.into_any_element(),
                tip_id: None,
                blurb: t("manage.romm.blurb"),
                actions,
                backdrop,
                caption,
                caps_row: None,
                kpi_cells,
            },
            cx,
        )
    }

    pub(super) fn render_download_folder_card(
        &self,
        app: &irori_settings_schema::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let folder = app.effective_romm_download_folder();
        let is_custom = !app.romm_download_folder.trim().is_empty();
        let subtitle = if is_custom {
            t("manage.romm.folder.custom_source")
        } else {
            t("manage.romm.folder.default_source")
        };
        render_folder_card(
            FolderCardProps {
                id: "romm-download-folder-card".into(),
                debug_id: Some("romm-download-folder-card".into()),
                title: t("manage.romm.folder.title"),
                display_path: shorten_home_path(&folder),
                subtitle,
                reveal_path: folder,
                open_id: "romm-folder-open".into(),
                change_id: "romm-folder-change".into(),
                reset_id: is_custom.then(|| "romm-folder-reset".into()),
                on_change: Box::new(cx.listener(|this, _, window, cx| {
                    this.pick_download_folder(window, cx);
                })),
                on_reset: is_custom.then(|| {
                    Box::new(cx.listener(|this, _, _, cx| this.reset_download_folder(cx)))
                        as RowClickFn
                }),
                medium_actions: true,
            },
            cx,
        )
    }

    pub(super) fn render_platforms_card(
        &mut self,
        platforms: &[RommPlatformConfig],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_ids: HashSet<u64> = platforms.iter().map(|p| p.platform_id).collect();
        self.platform_selects
            .retain(|id, _| active_ids.contains(id));
        self.expanded_platforms.retain(|id| active_ids.contains(id));
        let app = irori_ui::models(cx).settings.read(cx).app.clone();

        let c = UiColors::of(cx);
        let radius = cx.theme().radius;
        let accent = legible(c.primary, &[c.bg], ICON_CONTRAST, cx);
        let accent_tint = accent.opacity(0.14);
        let enabled_count = platforms.iter().filter(|p| p.enabled).count();
        let summary = t_args(
            "manage.romm.platforms.enabled_count",
            &[
                ("enabled", &enabled_count.to_string()),
                ("total", &platforms.len().to_string()),
            ],
        );

        let body: AnyElement = if platforms.is_empty() {
            div()
                .px_3p5()
                .py_3()
                .rounded(radius)
                .border_1()
                .border_color(c.hairline)
                .bg(c.bg)
                .text_sm()
                .text_color(c.muted)
                .child(t("manage.romm.platforms.empty"))
                .into_any_element()
        } else {
            let mut rows = Vec::with_capacity(platforms.len());
            for (idx, platform) in platforms.iter().enumerate() {
                let select = self.ensure_platform_select(platform, window, cx);
                let pid = platform.platform_id;
                let is_last = idx + 1 == platforms.len();
                let has_folder = platform
                    .download_folder
                    .as_deref()
                    .is_some_and(|folder| !folder.trim().is_empty());
                let options_toggle = self.platform_options_toggle(pid, cx);
                rows.push(
                    h_flex()
                        .id(ElementId::Name(format!("romm-platform-{pid}").into()))
                        .when(is_last, |row| {
                            row.debug_selector(|| "romm-platform-last".into())
                        })
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3p5()
                        .py_2()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2p5()
                                .child(
                                    Switch::new(ElementId::Name(
                                        format!("romm-platform-sw-{pid}").into(),
                                    ))
                                    .checked(platform.enabled)
                                    .on_click(cx.listener(
                                        move |this, checked: &bool, window, cx| {
                                            let next = *checked;
                                            this.update_platform(
                                                pid,
                                                |p| p.enabled = next,
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .font_medium()
                                        .truncate()
                                        .child(platform.name.clone()),
                                )
                                .when(has_folder, |row| {
                                    row.child(folder_badge(pid, accent_tint, accent))
                                })
                                .when(platform.rom_count > 0, |row| {
                                    row.child(Pill::neutral(platform.rom_count.to_string().into()))
                                }),
                        )
                        .child(div().flex_shrink_0().child(capsule_select(
                            &select,
                            IconName::Gamepad2,
                            Some(rems(13.5)),
                            window,
                            cx,
                        )))
                        .child(options_toggle)
                        .into_any_element(),
                );
                if self.expanded_platforms.contains(&pid) {
                    rows.push(self.render_platform_options(platform, &app, cx));
                }
            }
            platform_list(rows, cx).into_any_element()
        };

        card(cx)
            .id("romm-platforms-card")
            .w_full()
            .p_4()
            .gap_3()
            .child(card_header(
                card_title(
                    t("manage.romm.platforms.title"),
                    Some(("romm-platforms-tip".into(), t("manage.romm.platforms.tip"))),
                    cx,
                ),
                (!platforms.is_empty()).then(|| {
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .flex_shrink_0()
                        .child(summary)
                        .into_any_element()
                }),
            ))
            .child(body)
            .into_any_element()
    }
}

/// Small tinted folder halo marking a platform that has its own download
/// folder, so the choice stays visible while the row is collapsed.
fn folder_badge(platform_id: u64, tint: Hsla, color: Hsla) -> AnyElement {
    div()
        .id(ElementId::Name(
            format!("romm-platform-folder-{platform_id}").into(),
        ))
        .debug_selector(move || format!("romm-platform-folder-badge-{platform_id}"))
        .flex_shrink_0()
        .size(rems(1.3))
        .rounded_full()
        .bg(tint)
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(IconName::Folder).xsmall().text_color(color))
        .tooltip(|window, cx| plain_tooltip(t("manage.romm.platforms.folder_custom"), window, cx))
        .into_any_element()
}

/// Tallest the platform list grows before it scrolls.
const PLATFORM_LIST_MAX_REM: f32 = 22.0;

/// The platform rows, separated by hairlines, in a bordered list that grows
/// with them up to [`PLATFORM_LIST_MAX_REM`] and then scrolls.
///
/// The height cap sits on a plain wrapper rather than on the scrollable
/// itself: a scrollable with only `max_h` has no definite height for its
/// inner scroll area, which then grows to fit rows of text and is clipped
/// instead of scrolled. As a flex item of the capped wrapper it gets one.
fn platform_list(rows: Vec<AnyElement>, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .id("romm-platforms-list")
        .debug_selector(|| "romm-platforms-list".into())
        .w_full()
        .max_h(rems(PLATFORM_LIST_MAX_REM))
        .overflow_hidden()
        .rounded(theme.radius)
        .border_1()
        .border_color(hairline_color(cx))
        .bg(theme.background)
        .child(
            v_flex()
                .w_full()
                .overflow_y_scrollbar()
                .child(divided_stack(rows, cx)),
        )
}
