//! Media settings reuse the registry controls, including validation and reset.
mod priority;
use super::{SettingsForm, control_helpers::viewport_rem};
use crate::launch_programs::CapsuleBtnExt as _;
use crate::{
    launchbox::LaunchBoxPanel, registry::FieldSpec, screenscraper::ScreenScraperPanel,
    widgets::group_panel,
};
use gpui_kit::AppContext as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use gpui_kit::{IntoElement, Render};
use irori_services::screenscraper::RomMedia as _;
use irori_ui::{
    backend,
    components::{CapsuleBtn, GameCover},
    i18n::{t, t_args},
    models,
    style::KeyboardFocusable as _,
    theme::UiColors,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Area {
    Roms,
    Grid,
    Igdb,
    Local,
    Sources,
    Display,
}
pub(super) fn area(path: &str) -> Option<Area> {
    Some(match path {
        p if p.starts_with("iroriAmbientMedia.") => Area::Display,
        "panel.screenscraper" => Area::Roms,
        "steamGridDbApiKey" => Area::Grid,
        "iroriIgdb" | "panel.igdb" => Area::Igdb,
        "iroriLaunchBox" | "panel.launchbox" => Area::Local,
        "iroriPhysicalMediaLogos" | "iroriUi.programIconArt" => Area::Display,
        "iroriAutoFillArtwork" | "panel.artwork-backlog" | "panel.score-refresh" => return None,
        _ => Area::Sources,
    })
}
pub(super) const PROVIDERS: [&str; 5] = [
    "iroriGameDb",
    "iroriLutris",
    "iroriWikipedia",
    "iroriIgdb",
    "iroriVndb",
];

#[derive(Clone)]
struct DragSource(&'static str);
impl Render for DragSource {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .child(self.0)
    }
}
fn path(key: &str) -> Option<&'static str> {
    Some(match key {
        "GameDB" => "iroriGameDb",
        "VNDB" => "iroriVndb",
        "Wikipedia" => "iroriWikipedia",
        "Lutris" => "iroriLutris",
        "IGDB" => "iroriIgdb",
        "LaunchBox" => "iroriLaunchBox",
        _ => return None,
    })
}
impl SettingsForm {
    fn igdb_connected(&self, cx: &Context<Self>) -> bool {
        self.panels
            .get("panel.igdb")
            .cloned()
            .and_then(|v| v.downcast::<crate::igdb::IgdbPanel>().ok())
            .is_some_and(|p| p.read(cx).connected())
    }

    fn scraper_connected(&self, cx: &Context<Self>) -> bool {
        self.panels
            .get("panel.screenscraper")
            .cloned()
            .and_then(|v| v.downcast::<ScreenScraperPanel>().ok())
            .is_some_and(|p| p.read(cx).connected())
    }

    fn setup_target(&self, key: &str, cx: &Context<Self>) -> Option<&'static str> {
        match key {
            "IGDB" if !self.igdb_connected(cx) || !self.bool_value("iroriIgdb") => {
                Some("panel.igdb")
            }
            "SteamGridDB" if !backend(cx).steamgrid_key_saved_cached() => Some("steamGridDbApiKey"),
            "ScreenScraper"
                if !backend(cx).settings.app().screenscraper.enabled
                    || !self.scraper_connected(cx)
                    || backend(cx).screenscraper_progress().needs_login =>
            {
                Some("panel.screenscraper")
            }
            "LaunchBox"
                if !self.bool_value("iroriLaunchBox")
                    || self
                        .panels
                        .get("panel.launchbox")
                        .cloned()
                        .and_then(|v| v.downcast::<LaunchBoxPanel>().ok())
                        .is_none_or(|p| p.read(cx).stored_size().flatten().is_none()) =>
            {
                Some("iroriLaunchBox")
            }
            _ => None,
        }
    }

    fn media_status(&self, item: Area, cx: &Context<Self>) -> (SharedString, bool) {
        let manage = t("settings.game_defaults.wine.manage");
        let connect = t("settings.screenscraper.login");
        match item {
            Area::Roms => {
                let progress = backend(cx).screenscraper_progress();
                let linked = self.scraper_connected(cx);
                let title = if progress.needs_login {
                    connect.clone()
                } else if progress.active && !backend(cx).is_online() {
                    t("settings.media.wait_online")
                } else if progress.quota_reached {
                    t_args(
                        "settings.screenscraper.quota",
                        &[("remaining", "0"), ("max", "–")],
                    )
                } else if progress.paused {
                    t("settings.screenscraper.paused")
                } else if progress.active {
                    t_args(
                        "settings.screenscraper.progress",
                        &[
                            ("done", &progress.done.to_string()),
                            ("total", &progress.total.to_string()),
                        ],
                    )
                } else if linked && !backend(cx).settings.app().screenscraper.enabled {
                    t("settings.hud.mode.disabled")
                } else if linked {
                    format!("{} · {manage}", t("settings.screenscraper.connected")).into()
                } else {
                    connect
                };
                (title, false)
            }
            Area::Igdb => (
                if !self.igdb_connected(cx) {
                    connect
                } else if self.bool_value("iroriIgdb") {
                    t("settings.igdb.connected")
                } else {
                    t("settings.hud.mode.disabled")
                },
                false,
            ),
            Area::Grid => (
                if backend(cx).steamgrid_key_saved_cached() {
                    manage
                } else {
                    connect
                },
                false,
            ),
            Area::Local => {
                let size = self
                    .panels
                    .get("panel.launchbox")
                    .cloned()
                    .and_then(|v| v.downcast::<LaunchBoxPanel>().ok())
                    .and_then(|p| p.read(cx).stored_size());
                match size {
                    Some(None) if self.bool_value("iroriLaunchBox") => {
                        (t("settings.launchbox.download"), true)
                    }
                    Some(Some(_)) if !self.bool_value("iroriLaunchBox") => {
                        (t("settings.hud.mode.disabled"), false)
                    }
                    Some(Some(n)) => (
                        t_args(
                            "settings.launchbox.stored_badge",
                            &[("size", &irori_core::util::format_bytes(n))],
                        ),
                        false,
                    ),
                    _ => (manage, false),
                }
            }
            Area::Sources | Area::Display => (manage, false),
        }
    }

    fn card_details(
        &self,
        item: Area,
        cx: &Context<Self>,
    ) -> (
        &'static str,
        SharedString,
        SharedString,
        IconName,
        gpui_kit::Hsla,
    ) {
        let c = UiColors::of(cx);
        match item {
            Area::Roms => (
                "media-roms",
                "ScreenScraper".into(),
                t("settings.media.roms"),
                IconName::Gamepad2,
                cx.theme().magenta,
            ),
            Area::Grid => (
                "media-grid",
                "SteamGridDB".into(),
                t("settings.media.grid"),
                IconName::Image,
                cx.theme().blue,
            ),
            Area::Igdb => (
                "media-igdb",
                "IGDB".into(),
                t("settings.field.igdb.tip"),
                IconName::LibraryBig,
                c.primary,
            ),
            Area::Local => (
                "media-local",
                "LaunchBox".into(),
                t("settings.media.local"),
                IconName::DatabaseBackup,
                c.success,
            ),
            Area::Sources => (
                "media-sources",
                t("settings.media.sources"),
                backend(cx)
                    .settings
                    .app()
                    .ordered_sources()
                    .iter()
                    .filter(|k| {
                        self.setup_target(k, cx).is_none()
                            && path(k).is_none_or(|p| self.bool_value(p))
                    })
                    .take(4)
                    .map(|k| {
                        if *k == "Store" {
                            t("settings.media.store").to_string()
                        } else {
                            k.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
                    .into(),
                IconName::Layers,
                c.primary,
            ),
            Area::Display => (
                "media-display",
                t("settings.media.playback"),
                format!(
                    "{} · {}",
                    t("settings.field.game_previews.label"),
                    t("settings.field.ui_program_icon_art.label")
                )
                .into(),
                IconName::SlidersHorizontal,
                c.muted,
            ),
        }
    }
    fn media_card(
        &self,
        item: Area,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        let c = UiColors::of(cx);
        let (id, title, description, icon, color) = self.card_details(item, cx);
        let wide = matches!(item, Area::Sources | Area::Display);
        let selected = self.media_open == Some(item);
        let (status, download) = self.media_status(item, cx);
        let linked = match item {
            Area::Roms => {
                self.scraper_connected(cx) && !backend(cx).screenscraper_progress().needs_login
            }
            Area::Grid => backend(cx).steamgrid_key_saved_cached(),
            Area::Igdb => self.igdb_connected(cx),
            Area::Local => self
                .panels
                .get("panel.launchbox")
                .cloned()
                .and_then(|v| v.downcast::<LaunchBoxPanel>().ok())
                .and_then(|p| p.read(cx).stored_size())
                .flatten()
                .is_some(),
            _ => false,
        };
        let arrow = if selected {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let label = h_flex()
            .gap_1()
            .items_center()
            .text_xs()
            .child(if selected {
                t("settings.media.close")
            } else {
                if linked && matches!(item, Area::Igdb) && self.bool_value("iroriIgdb") {
                    t("settings.game_defaults.wine.manage")
                } else {
                    status
                }
            })
            .child(Icon::new(arrow));
        let copy = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(div().font_semibold().child(title))
            .child(div().text_xs().text_color(c.muted).child(description));
        let badge = h_flex()
            .flex_shrink_0()
            .p_2()
            .rounded(rems(0.7))
            .bg(color.opacity(0.13))
            .text_color(color)
            .child(Icon::new(icon));
        let action = if wide {
            label.into_any_element()
        } else if download && !selected {
            label
                .id("media-download-launchbox")
                .rounded_full()
                .px_3()
                .py_1()
                .bg(c.primary.opacity(0.12))
                .border_1()
                .border_color(c.primary)
                .keyboard_focusable(cx)
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    if let Some(panel) = this
                        .panels
                        .get("panel.launchbox")
                        .cloned()
                        .and_then(|v| v.downcast::<LaunchBoxPanel>().ok())
                    {
                        panel.update(cx, |p, cx| p.download(window, cx));
                        this.media_open = Some(Area::Local);
                        cx.notify();
                    }
                }))
                .into_any_element()
        } else {
            label
                .rounded_full()
                .px_3()
                .py_1()
                .bg(c.fg.opacity(0.055))
                .border_1()
                .border_color(c.hairline)
                .into_any_element()
        };
        let card = if wide || narrow {
            h_flex()
                .items_center()
                .w_full()
                .child(badge)
                .child(copy)
                .child(action)
        } else {
            v_flex()
                .flex_1()
                .min_w_0()
                .items_start()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(badge)
                        .when(linked, |r| {
                            r.child(Icon::new(IconName::Check).text_color(c.success))
                        }),
                )
                .child(copy)
                .child(action)
        };
        card.id(id)
            .debug_selector(move || id.into())
            .p_3()
            .gap_3()
            .rounded(rems(0.9))
            .border_1()
            .border_color(if selected { c.primary } else { c.hairline })
            .bg(if selected {
                c.primary.opacity(0.1)
            } else {
                c.secondary
            })
            .when(!wide && !selected, |card| {
                card.bg(gpui_kit::linear_gradient(
                    125.,
                    gpui_kit::linear_color_stop(color.opacity(0.085), 0.),
                    gpui_kit::linear_color_stop(c.secondary, 1.),
                ))
            })
            .cursor_pointer()
            .keyboard_focusable(cx)
            .hover(move |d| d.border_color(c.primary.opacity(0.65)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.media_open = (!selected).then_some(item);
                cx.notify();
            }))
    }

    fn media_rows(
        &self,
        fields: &[&'static FieldSpec],
        item: Option<Area>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let narrow = viewport_rem(window) < 62.;
        let mut rows = group_panel(cx)
            .rounded(rems(0.9))
            .when(item.is_none(), |panel| {
                panel.bg(gpui_kit::linear_gradient(
                    110.,
                    gpui_kit::linear_color_stop(cx.theme().blue.opacity(0.16), 0.),
                    gpui_kit::linear_color_stop(cx.theme().magenta.opacity(0.10), 1.),
                ))
            });
        let mut rows_to_show: Vec<_> = fields
            .iter()
            .copied()
            .filter(|f| area(f.path) == item)
            .filter(|f| f.path != "iroriIgdb" || self.igdb_connected(cx))
            .collect();
        if item == Some(Area::Sources) {
            rows = rows.child(self.priority_rows(fields, window, cx));
            rows_to_show.retain(|f| !PROVIDERS.contains(&f.path));
            rows_to_show
                .sort_by_key(|f| matches!(f.path, "iroriSteamTitleMatch" | "iroriSteamTagLimit"));
        }
        if item.is_none() {
            let c = UiColors::of(cx);
            let reviews = backend(cx).media_review().0;
            let lib = models(cx).library.read(cx);
            let (total, covers, backgrounds) = lib
                .snapshot
                .games
                .iter()
                .filter(|g| !g.is_dlc && !lib.user.hidden.contains(&g.id().key()))
                .fold((0usize, 0usize, 0usize), |(n, a, d), g| {
                    (
                        n + 1,
                        a + usize::from(g.cover_art().is_some()),
                        d + usize::from(
                            g.art_background
                                .as_deref()
                                .is_some_and(|s| !s.trim().is_empty()),
                        ),
                    )
                });
            let retry = !self.artwork_backlog_visible
                && total > 0
                && backend(cx).is_online()
                && (covers < total || backgrounds < total);
            rows_to_show.sort_by_key(|f| match f.path {
                "panel.artwork-backlog" => 0,
                "iroriAutoFillArtwork" => 1,
                _ => 2,
            });
            rows = rows.child(
                h_flex()
                    .w_full()
                    .px_4()
                    .pt_3()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(Icon::new(IconName::Sparkles).text_color(c.primary))
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .child(t("settings.media.library_art")),
                    )
                    .child(div().flex_1())
                    .when(total > 0, |row| {
                        row.child(div().text_xs().text_color(c.muted).child(format!(
                            "{} {covers}/{total}  ·  {} {backgrounds}/{total}",
                            t("settings.art.cover"),
                            t("settings.art.background")
                        )))
                    })
                    .when(retry, |row| {
                        row.child(
                            CapsuleBtn::outline(
                                "media-check-again",
                                t("settings.saves.ludusavi_check_again"),
                            )
                            .on_press(|_, _, cx| {
                                let lib = models(cx).library.read(cx);
                                let ids = lib
                                    .snapshot
                                    .games
                                    .iter()
                                    .filter(|g| {
                                        !g.is_dlc
                                            && !lib.user.hidden.contains(&g.id().key())
                                            && (g.cover_art().is_none()
                                                || g.art_background
                                                    .as_deref()
                                                    .is_none_or(|s| s.trim().is_empty()))
                                    })
                                    .map(|g| g.id())
                                    .collect::<Vec<_>>();
                                if !ids.is_empty() {
                                    backend(cx).start_artwork_fill(
                                        ids,
                                        irori_services::ArtworkFillKind::LibraryBacklog,
                                        true,
                                    );
                                }
                            }),
                        )
                    })
                    .when(reviews > 0, |row| {
                        row.child(
                            CapsuleBtn::outline(
                                "media-review",
                                format!(
                                    "ScreenScraper · {} ({reviews})",
                                    t("manage.rom_sources.review")
                                )
                                .into(),
                            )
                            .on_press(|_, w, cx| {
                                irori_ui::hooks::open_scrape_dialog(vec![], w, cx)
                            }),
                        )
                    }),
            );
        }
        for f in rows_to_show {
            if f.path == "iroriSteamTitleMatch" {
                rows = rows.child(div().px_4().pt_3().font_semibold().child("Steam"));
            }
            let row = self.render_next_row(&[f], &mut 0, (false, narrow, false), window, cx);
            if f.path == "iroriAutoFillArtwork" && !narrow {
                let lib = models(cx).library.read(cx);
                let covers = lib
                    .snapshot
                    .games
                    .iter()
                    .filter(|g| g.cover_art().is_some() && !lib.user.hidden.contains(&g.id().key()))
                    .take(3);
                let art = h_flex()
                    .items_center()
                    .children(covers.enumerate().map(|(i, g)| {
                        div()
                            .when(i > 0, |el| el.ml(rems(-0.6)))
                            .when(i != 1, |el| el.pt_2())
                            .child(
                                GameCover::new(g.clone())
                                    .width(rems(3.9))
                                    .height(rems(if i == 1 { 5.85 } else { 5.35 }))
                                    .radius(gpui_kit::px(7.)),
                            )
                    }));
                rows = rows.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .pr_4()
                        .py_3()
                        .child(div().flex_1().min_w_0().child(row))
                        .child(art),
                );
            } else {
                rows = rows.child(row);
            }
        }
        rows
    }

    pub(super) fn media_page(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let narrow = viewport_rem(window) < 62.;
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(self.media_rows(fields, None, window, cx))
            .child(
                div()
                    .pt_1()
                    .font_semibold()
                    .child(t("settings.group.artwork_sources")),
            );
        let columns = if narrow {
            1
        } else if viewport_rem(window) < 70. {
            2
        } else {
            4
        };
        for group in [Area::Roms, Area::Grid, Area::Igdb, Area::Local].chunks(columns) {
            body = body.child(
                h_flex().items_stretch().w_full().gap_3().children(
                    group
                        .iter()
                        .map(|&item| self.media_card(item, narrow, cx).into_any_element()),
                ),
            );
            if let Some(item) = self.media_open.filter(|a| group.contains(a)) {
                body = body.child(self.media_rows(fields, Some(item), window, cx));
            }
        }
        for item in [Area::Sources, Area::Display] {
            body = body.child(self.media_card(item, narrow, cx));
            if self.media_open == Some(item) {
                body = body.child(self.media_rows(fields, Some(item), window, cx));
            }
        }
        body
    }
}
