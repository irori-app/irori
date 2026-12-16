//! Hero header, ROM download folder card, and platform system-mapping list
//! for [`super::RommDetailPanel`].

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    linear_color_stop, linear_gradient, rems,
};
use irori_emulation::{RommPlatformConfig, RommStatusSnapshot};
use irori_engines::systems::{self, System};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::surface::{hairline, hairline_color, hairline_strong};

use crate::common::{capsule_select, card, info_tip, plain_tooltip};

use super::super::model::{StatusTone, shorten_home_path, status_pill};
use super::{RommDetailPanel, SystemChoice};

pub(super) fn system_choices() -> Vec<SystemChoice> {
    let mut items = Vec::with_capacity(systems::all().len() + 1);
    items.push(SystemChoice {
        value: SharedString::new_static(""),
        title: t("manage.romm.platforms.unmapped"),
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
    crate::format::relative_time(then, irori_core::util::unix_now())
}

impl RommDetailPanel {
    pub(super) fn render_hero(
        &self,
        enabled: bool,
        status: &RommStatusSnapshot,
        expired: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border_strong = hairline_strong(cx);
        let border = hairline_color(cx);
        let accent = theme.info;
        let accent_icon = legible(
            accent,
            &[theme.background, theme.secondary],
            ICON_CONTRAST,
            cx,
        );
        let mono = theme.mono_font_family.clone();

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
            Button::new("romm-turn-on")
                .debug_selector(|| "romm-turn-on".into())
                .primary()
                .rounded_full()
                .min_h(rems(2.0))
                .label(t("manage.accounts.turn_on"))
                .on_click(cx.listener(|this, _, _, cx| this.set_enabled(true, cx)))
                .into_any_element()
        } else if status.connected {
            Button::new("romm-disconnect")
                .debug_selector(|| "romm-disconnect".into())
                .ghost()
                .rounded_full()
                .min_h(rems(2.0))
                .icon(IconName::Unlink)
                .label(t("manage.accounts.disconnect"))
                .loading(self.disconnecting)
                .disabled(self.disconnecting)
                .on_click(cx.listener(|this, _, window, cx| this.confirm_disconnect(window, cx)))
                .into_any_element()
        } else {
            Button::new("romm-connect-hero")
                .debug_selector(|| "romm-connect-hero".into())
                .primary()
                .rounded_full()
                .min_h(rems(2.0))
                .icon(IconName::Link)
                .label(t("manage.accounts.connect"))
                .loading(self.connecting)
                .disabled(self.connecting)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.connect(None, false, window, cx);
                }))
                .into_any_element()
        };

        let turn_off = enabled.then(|| {
            div()
                .id("romm-turn-off-tip")
                .tooltip(|window, cx| {
                    plain_tooltip(t("manage.accounts.turn_off_tooltip"), window, cx)
                })
                .child(
                    Button::new("romm-turn-off")
                        .debug_selector(|| "romm-turn-off".into())
                        .small()
                        .ghost()
                        .rounded_full()
                        .icon(IconName::PowerOff)
                        .label(t("manage.accounts.turn_off"))
                        .on_click(cx.listener(|this, _, _, cx| this.set_enabled(false, cx))),
                )
        });

        let ambient = if enabled && status.connected {
            linear_gradient(
                135.,
                linear_color_stop(accent.opacity(0.14), 0.0),
                linear_color_stop(theme.secondary, 0.55),
            )
        } else {
            linear_gradient(
                135.,
                linear_color_stop(accent.opacity(0.06), 0.0),
                linear_color_stop(theme.secondary, 0.45),
            )
        };

        let kpi_strip = (enabled && status.connected).then(|| {
            let enabled_platforms = status.platforms.iter().filter(|p| p.enabled).count();
            let cells: [(SharedString, SharedString); 4] = [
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
            ];
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_2p5()
                .pt_3()
                .border_t_1()
                .border_color(border)
                .children(cells.into_iter().map(|(val, lbl)| {
                    v_flex()
                        .flex_1()
                        .min_w(rems(8.5))
                        .px_3()
                        .py_2()
                        .gap_0p5()
                        .rounded(theme.radius)
                        .bg(theme.background.opacity(0.45))
                        .border_1()
                        .border_color(border)
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_base()
                                .font_bold()
                                .min_w_0()
                                .truncate()
                                .child(val),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .min_w_0()
                                .truncate()
                                .child(lbl),
                        )
                }))
        });

        v_flex()
            .id("romm-detail-hero")
            .debug_selector(|| "romm-detail-hero".into())
            .w_full()
            .p_4()
            .gap_3()
            .rounded(theme.radius_lg)
            .bg(ambient)
            .border_1()
            .border_color(border_strong)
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
                            .min_w(rems(14.0))
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w_11()
                                    .h_11()
                                    .rounded_full()
                                    .bg(if enabled && status.connected {
                                        accent.opacity(0.18)
                                    } else {
                                        theme.background.opacity(0.6)
                                    })
                                    .border_1()
                                    .border_color(if enabled && status.connected {
                                        accent.opacity(0.48)
                                    } else {
                                        border
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(StoreLogo::Romm.icon().size(rems(1.35)).text_color(
                                        if enabled && status.connected {
                                            accent_icon
                                        } else {
                                            muted
                                        },
                                    )),
                            )
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xl()
                                            .font_bold()
                                            .min_w_0()
                                            .truncate()
                                            .child(t("manage.romm.name")),
                                    )
                                    .child(state_pill)
                                    .child(info_tip("romm-blurb", t("manage.romm.blurb"), cx)),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(primary_cta)
                            .children(turn_off),
                    ),
            )
            .children(kpi_strip)
            .into_any_element()
    }

    pub(super) fn render_download_folder_card(
        &self,
        app: &irori_core::AppSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let folder = app.effective_romm_download_folder();
        let is_custom = !app.romm_download_folder.trim().is_empty();
        let display_path = shorten_home_path(&folder);
        let subtitle = if is_custom {
            t("manage.romm.folder.custom_source")
        } else {
            t("manage.romm.folder.default_source")
        };

        card(cx)
            .id("romm-download-folder-card")
            .w_full()
            .p_4()
            .gap_3()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .min_w_0()
                    .truncate()
                    .child(t("manage.romm.folder.title")),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3p5()
                    .py_3()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(hairline_color(cx))
                    .bg(theme.background)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(12.0))
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .min_w_0()
                                    .truncate()
                                    .child(display_path),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .min_w_0()
                                    .truncate()
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                Button::new("romm-folder-open")
                                    .small()
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::FolderOpen)
                                    .tooltip(t("manage.accounts.folder.open"))
                                    .accessibility_label(t("manage.accounts.folder.open"))
                                    .on_click(move |_, _, cx| cx.reveal_path(&folder)),
                            )
                            .child(
                                Button::new("romm-folder-change")
                                    .outline()
                                    .rounded_full()
                                    .min_h(rems(2.0))
                                    .label(t("manage.accounts.folder.change"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_download_folder(window, cx);
                                    })),
                            )
                            .when(is_custom, |row| {
                                row.child(
                                    Button::new("romm-folder-reset")
                                        .ghost()
                                        .rounded_full()
                                        .min_h(rems(2.0))
                                        .label(t("manage.accounts.folder.reset"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reset_download_folder(cx);
                                        })),
                                )
                            }),
                    ),
            )
            .into_any_element()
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

        let (muted, radius, secondary, background, accent) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.radius,
                theme.secondary,
                theme.background,
                legible(theme.primary, &[theme.background], ICON_CONTRAST, cx),
            )
        };
        let accent_tint = accent.opacity(0.14);
        let border = hairline_color(cx);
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
                .border_color(border)
                .bg(background)
                .text_sm()
                .text_color(muted)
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
                                    row.child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(secondary)
                                            .border_1()
                                            .border_color(border)
                                            .text_xs()
                                            .text_color(muted)
                                            .flex_shrink_0()
                                            .child(platform.rom_count.to_string()),
                                    )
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
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
                                    .min_w_0()
                                    .truncate()
                                    .child(t("manage.romm.platforms.title")),
                            )
                            .child(info_tip(
                                "romm-platforms-tip",
                                t("manage.romm.platforms.tip"),
                                cx,
                            )),
                    )
                    .when(!platforms.is_empty(), |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .flex_shrink_0()
                                .child(summary),
                        )
                    }),
            )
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
    let mut scroll = v_flex().w_full().overflow_y_scrollbar();
    for (idx, row) in rows.into_iter().enumerate() {
        if idx > 0 {
            scroll = scroll.child(hairline(cx));
        }
        scroll = scroll.child(row);
    }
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
        .child(scroll)
}
