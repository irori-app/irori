//! Installed native Linux applications picker tab for [`SideloadDialog`] (Linux only).
//!
//! Discovers installed native Linux `.desktop` entries off the UI thread via
//! `SideloadPort::list_desktop_apps`, filters to games by default (hiding
//! emulators and utilities) with a "Show all apps" `Switch`, supports instant
//! search, refresh, multi-select batch add with `ArtworkFillKind::AutoNewGames`,
//! and actionable Flatpak host-spawn override guidance.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    Disableable as _, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
    v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Focusable as _, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task, Window, div, px, rems,
    size,
};
use irori_core_io::desktop_apps::{DesktopAppsHostState, InstalledDesktopApp};
use irori_core_io::flatpak::FLATPAK_HOST_OVERRIDE_CMD;
use irori_ui::backend;
use irori_ui::components::{Pill, PillTone, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::sideload::{SideloadApp, SideloadPlatform};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::tooltip::plain as plain_tooltip;

use crate::dialogs::{CapsuleBtnExt as _, icon_btn, muted_xs, outline_btn, text};

use super::SideloadDialog;
use super::helpers::{cap_input, danger_banner};

const ROW_REMS: f32 = 3.0;
const MAX_VISIBLE_ROWS: usize = 8;

#[derive(Debug, Clone, Default)]
pub(super) enum DesktopAppsLoadState {
    #[default]
    Idle,
    Loading,
    Ready(Vec<InstalledDesktopApp>),
    HostBlocked,
    Unavailable,
    Error(SharedString),
}

#[derive(Default)]
pub(super) struct DesktopAppsPickerState {
    pub(super) state: DesktopAppsLoadState,
    pub(super) selected: HashSet<String>,
    pub(super) show_all: bool,
    pub(super) copied: bool,
    pub(super) row_sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    pub(super) sized_for: (usize, Pixels),
    pub(super) _load_task: Option<Task<()>>,
}

/// Filter discovered desktop apps by Games-only vs All and a case-insensitive
/// search query matching name, Desktop File ID, command, or comment.
pub(super) fn filter_apps<'a>(
    apps: &'a [InstalledDesktopApp],
    query: &str,
    show_all: bool,
) -> Vec<&'a InstalledDesktopApp> {
    let q = query.trim().to_ascii_lowercase();
    apps.iter()
        .filter(|app| show_all || app.is_game)
        .filter(|app| {
            if q.is_empty() {
                return true;
            }
            app.name.to_ascii_lowercase().contains(&q)
                || app.desktop_id.to_ascii_lowercase().contains(&q)
                || app.exec_program.to_ascii_lowercase().contains(&q)
                || app
                    .comment
                    .as_deref()
                    .is_some_and(|c| c.to_ascii_lowercase().contains(&q))
        })
        .collect()
}

/// Convert a discovered [`InstalledDesktopApp`] into a UI [`SideloadApp`] for
/// persistence through [`irori_ui::store_ports::sideload::SideloadPort`].
pub(super) fn to_sideload_app(app: &InstalledDesktopApp) -> SideloadApp {
    let exe_path = std::path::Path::new(&app.exec_program);
    let (executable, command) = if exe_path.is_absolute() && app.exec_args.is_empty() {
        (Some(exe_path.to_path_buf()), None)
    } else {
        let exe = exe_path.is_absolute().then(|| exe_path.to_path_buf());
        (exe, Some(app.command_string()))
    };
    SideloadApp {
        title: app.name.clone(),
        executable,
        platform: SideloadPlatform::Linux,
        icon_art: app.icon_ref.clone(),
        install_folder: app.working_dir.clone(),
        description: app.comment.clone(),
        command,
        desktop_entry_id: Some(app.desktop_id.clone()),
        terminal: app.terminal,
        try_exec: app.try_exec.clone(),
        ..Default::default()
    }
}

fn app_icon_thumb(app: &InstalledDesktopApp, window: &Window, cx: &mut App) -> AnyElement {
    let c = UiColors::of(cx);
    let art_src = app
        .icon_path
        .as_deref()
        .map(|p| p.to_string_lossy().into_owned())
        .or_else(|| app.icon_ref.clone());
    if let Some(src) = art_src {
        let width_px = physical_width(rems(2.0), window);
        if let Some(img) = art_img(&src, width_px, true, cx) {
            return div()
                .size(rems(2.0))
                .flex_shrink_0()
                .rounded(rems(0.45))
                .overflow_hidden()
                .child(img.size_full().object_fit(ObjectFit::Contain))
                .into_any_element();
        }
    }
    icon_halo(IconName::AppWindow, c.primary, rems(2.0), cx).into_any_element()
}

fn subtitle_text(app: &InstalledDesktopApp) -> String {
    if app.exec_args.is_empty() {
        app.exec_program.clone()
    } else {
        format!("{} {}", app.exec_program, app.exec_args.join(" "))
    }
}

impl SideloadDialog {
    pub(super) fn enter_desktop_apps_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.s.desktop_apps_mode {
            self.leave_flatpak_mode(SideloadPlatform::Linux, window, cx);
            self.leave_ms_store_mode();
            self.s.desktop_apps_mode = true;
            self.s.emulated = false;
            self.s.rom_auto_switched = None;
            self.platform = SideloadPlatform::Linux;
            self.error = None;
            self.ensure_desktop_apps_loaded(window, cx);
            self.desktop_apps_search.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn leave_desktop_apps_mode(&mut self) {
        self.s.desktop_apps_mode = false;
    }

    pub(super) fn ensure_desktop_apps_loaded(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.s.desktop_apps.state, DesktopAppsLoadState::Idle) {
            self.refresh_desktop_apps(window, cx);
        }
    }

    pub(super) fn refresh_desktop_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = crate::sideload_store(cx);
        if cfg!(test) && store.is_none() {
            return;
        }
        self.s.desktop_apps.state = DesktopAppsLoadState::Loading;
        self.s.desktop_apps.copied = false;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            match store {
                Some(port) => port.list_desktop_apps().await,
                None => irori_core_io::desktop_apps::list_installed_apps().await,
            }
        });
        self.s.desktop_apps._load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, _, cx| {
                this.s.desktop_apps.state = match result {
                    Ok(DesktopAppsHostState::Ready(apps)) => {
                        let valid_ids: HashSet<&str> =
                            apps.iter().map(|a| a.desktop_id.as_str()).collect();
                        this.s
                            .desktop_apps
                            .selected
                            .retain(|id| valid_ids.contains(id.as_str()));
                        DesktopAppsLoadState::Ready(apps)
                    }
                    Ok(DesktopAppsHostState::HostSpawnBlocked) => DesktopAppsLoadState::HostBlocked,
                    Ok(DesktopAppsHostState::Unavailable) => DesktopAppsLoadState::Unavailable,
                    Err(e) => DesktopAppsLoadState::Error(format!("{e:#}").into()),
                };
                cx.notify();
            }) {
                tracing::debug!("sideload dialog closed before desktop apps resolved: {e:#}");
            }
        }));
    }

    pub(super) fn existing_desktop_entry_ids(&self, cx: &App) -> HashSet<String> {
        let editing = self.editing.as_deref();
        crate::sideload_store(cx)
            .map(|store| {
                store
                    .games()
                    .into_iter()
                    .filter(|g| Some(g.app_name.as_str()) != editing)
                    .filter_map(|g| g.desktop_entry_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn desktop_apps_selected_count(&self, cx: &App) -> usize {
        let existing = self.existing_desktop_entry_ids(cx);
        self.s
            .desktop_apps
            .selected
            .iter()
            .filter(|id| !existing.contains(id.as_str()))
            .count()
    }

    pub(super) fn toggle_desktop_app(&mut self, desktop_id: &str, cx: &mut Context<Self>) {
        if self.existing_desktop_entry_ids(cx).contains(desktop_id) {
            return;
        }
        if !self.s.desktop_apps.selected.remove(desktop_id) {
            self.s.desktop_apps.selected.insert(desktop_id.to_string());
        }
        self.error = None;
        cx.notify();
    }

    pub(super) fn batch_add_desktop_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.s.saving {
            return;
        }
        let DesktopAppsLoadState::Ready(apps) = &self.s.desktop_apps.state else {
            return;
        };
        let existing = self.existing_desktop_entry_ids(cx);
        let chosen: Vec<InstalledDesktopApp> = apps
            .iter()
            .filter(|a| {
                self.s.desktop_apps.selected.contains(&a.desktop_id)
                    && !existing.contains(&a.desktop_id)
            })
            .cloned()
            .collect();
        if chosen.is_empty() {
            return self.set_error(t("library.sideload.desktop_apps.hint_select"), cx);
        }
        let Some(store) = crate::sideload_store(cx) else {
            return self.set_error(t("library.sideload.error.unavailable"), cx);
        };
        let b = backend(cx);
        (self.s.saving, self.error) = (true, None);
        cx.notify();

        let task = irori_ui::run(cx, async move {
            let mut added_ids = Vec::with_capacity(chosen.len());
            let mut first_err: Option<String> = None;
            for app in chosen {
                match store.add_app(to_sideload_app(&app)).await {
                    Ok(id) => added_ids.push(id),
                    Err(e) => {
                        tracing::warn!("adding desktop app {}: {e:#}", app.desktop_id);
                        if first_err.is_none() {
                            first_err = Some(format!("{e:#}"));
                        }
                    }
                }
            }
            if !added_ids.is_empty() {
                b.metadata.start_artwork_fill(
                    added_ids.clone(),
                    irori_services::ArtworkFillKind::AutoNewGames,
                    false,
                );
            }
            Ok((added_ids.len(), first_err))
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                this.s.saving = false;
                match result {
                    Ok((added, err)) if added > 0 => {
                        this.s.saved = true;
                        w.close_dialog(cx);
                        let msg = if added == 1 {
                            t("library.sideload.desktop_apps.added_one")
                        } else {
                            t_args(
                                "library.sideload.desktop_apps.added_other",
                                &[("count", &added.to_string())],
                            )
                        };
                        w.push_notification(irori_ui::toast::Toast::success(msg).build(cx), cx);
                        if let Some(e) = err {
                            tracing::warn!("partial desktop app import failure: {e}");
                        }
                    }
                    Ok((_, Some(err))) => this.error = Some(err.into()),
                    Ok(_) => {}
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            }) {
                tracing::debug!("sideload dialog closed before batch add finished: {e:#}");
            }
        })
        .detach();
    }

    fn render_desktop_apps_rows(
        &self,
        range: Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let DesktopAppsLoadState::Ready(apps) = &self.s.desktop_apps.state else {
            return Vec::new();
        };
        let query = text(&self.desktop_apps_search, cx);
        let filtered = filter_apps(apps, &query, self.s.desktop_apps.show_all);
        let existing = self.existing_desktop_entry_ids(cx);
        let c = UiColors::of(cx);
        let hover = c.secondary.opacity(0.65);

        range
            .filter_map(|ix| filtered.get(ix).copied().map(|app| (ix, app)))
            .map(|(ix, app)| {
                let in_library = existing.contains(&app.desktop_id);
                let checked = !in_library && self.s.desktop_apps.selected.contains(&app.desktop_id);
                let id_click = app.desktop_id.clone();
                let id_cb = app.desktop_id.clone();
                let subtitle = subtitle_text(app);
                let tip = app
                    .comment
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .map(SharedString::from);

                let cb = Checkbox::new(ElementId::Name(format!("desktop-app-cb-{ix}").into()))
                    .checked(checked || in_library)
                    .disabled(in_library)
                    .accessibility_label(app.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_desktop_app(&id_cb, cx);
                    }));

                let mut row = h_flex()
                    .id(ElementId::Name(format!("desktop-app-row-{ix}").into()))
                    .w_full()
                    .h(rems(ROW_REMS))
                    .items_center()
                    .gap_2p5()
                    .px_3()
                    .border_b_1()
                    .border_color(c.hairline.opacity(0.6))
                    .when(!in_library, |el| {
                        el.cursor_pointer()
                            .keyboard_focusable(cx)
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_desktop_app(&id_click, cx);
                            }))
                    })
                    .when(checked, |el| el.bg(c.primary.opacity(0.12)))
                    .child(div().flex_shrink_0().child(cb))
                    .child(app_icon_thumb(app, window, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_sm()
                                            .font_medium()
                                            .text_color(c.fg)
                                            .truncate()
                                            .child(app.name.clone()),
                                    )
                                    .when(in_library, |r| {
                                        r.child(div().flex_shrink_0().child(Pill::tonal(
                                            t("library.sideload.flatpak.in_library"),
                                            PillTone::Success,
                                        )))
                                    })
                                    .when(app.terminal, |r| {
                                        r.child(div().flex_shrink_0().child(Pill::neutral(t(
                                            "library.sideload.desktop_apps.terminal_badge",
                                        ))))
                                    }),
                            )
                            .child(muted_xs(subtitle.into(), cx).min_w_0().truncate()),
                    );

                if let Some(tip) = tip {
                    row = row.tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx));
                }
                row.into_any_element()
            })
            .collect()
    }

    fn render_desktop_apps_blocked(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let copy_lbl = if self.s.desktop_apps.copied {
            t("library.sideload.flatpak.copied")
        } else {
            t("library.sideload.flatpak.copy_command")
        };
        let copy_btn = outline_btn(
            "desktop-apps-copy-override",
            copy_lbl,
            cx.listener(|this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    FLATPAK_HOST_OVERRIDE_CMD.to_string(),
                ));
                this.s.desktop_apps.copied = true;
                cx.notify();
            }),
        )
        .with_size(Size::XSmall)
        .with_icon(if self.s.desktop_apps.copied {
            IconName::Check
        } else {
            IconName::Copy
        });
        v_flex()
            .id("sideload-desktop-apps-blocked")
            .debug_selector(|| "sideload-desktop-apps-blocked".into())
            .w_full()
            .p_3()
            .gap_2()
            .rounded(rems(0.75))
            .bg(c.warning.opacity(0.1))
            .border_1()
            .border_color(c.warning.opacity(0.35))
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.fg)
                    .child(t("library.sideload.desktop_apps.host_blocked_title")),
            )
            .child(muted_xs(
                t("library.sideload.desktop_apps.host_blocked_body"),
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_2p5()
                    .py_1p5()
                    .rounded(rems(0.5))
                    .bg(c.bg.opacity(0.75))
                    .border_1()
                    .border_color(c.hairline)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(c.fg)
                            .child(FLATPAK_HOST_OVERRIDE_CMD),
                    )
                    .child(copy_btn),
            )
            .into_any_element()
    }

    fn render_desktop_apps_ready(
        &mut self,
        total: usize,
        count: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let row_h = window.rem_size() * ROW_REMS;
        if self.s.desktop_apps.sized_for != (count, row_h) {
            self.s.desktop_apps.row_sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.s.desktop_apps.sized_for = (count, row_h);
        }
        let show_all_switch = Switch::new("desktop-apps-show-all")
            .label(t("library.sideload.desktop_apps.show_all"))
            .checked(self.s.desktop_apps.show_all)
            .on_change(cx.listener(|this, v: &bool, _, cx| {
                this.s.desktop_apps.show_all = *v;
                cx.notify();
            }));
        let refresh_btn = icon_btn(
            ElementId::Name("desktop-apps-refresh".into()),
            IconName::RefreshCw,
            t("library.sideload.flatpak.refresh"),
            cx.listener(|this, _, w, cx| this.refresh_desktop_apps(w, cx)),
        )
        .with_size(Size::Small);
        let toolbar = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .p_2()
            .border_b_1()
            .border_color(c.hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(cap_input(&self.desktop_apps_search, window, cx)),
            )
            .child(div().flex_shrink_0().child(show_all_switch))
            .child(refresh_btn);

        let body: AnyElement = if count == 0 {
            let empty_msg = if total == 0 {
                t("library.sideload.desktop_apps.empty")
            } else if !self.s.desktop_apps.show_all
                && text(&self.desktop_apps_search, cx).is_empty()
            {
                t("library.sideload.desktop_apps.no_games")
            } else {
                t("library.sideload.desktop_apps.no_match")
            };
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_4()
                .child(muted_xs(empty_msg, cx))
                .when(!self.s.desktop_apps.show_all && total > 0, |row| {
                    row.child(
                        outline_btn(
                            "desktop-apps-empty-show-all",
                            t("library.sideload.desktop_apps.show_all"),
                            cx.listener(|this, _, _, cx| {
                                this.s.desktop_apps.show_all = true;
                                cx.notify();
                            }),
                        )
                        .with_size(Size::XSmall),
                    )
                })
                .into_any_element()
        } else {
            let list_h = rems((count.min(MAX_VISIBLE_ROWS) as f32) * ROW_REMS);
            v_virtual_list(
                cx.entity(),
                "sideload-desktop-apps-list",
                self.s.desktop_apps.row_sizes.clone(),
                |this, range, window, cx| this.render_desktop_apps_rows(range, window, cx),
            )
            .h(list_h)
            .w_full()
            .into_any_element()
        };

        let count_label = if count == 1 {
            t("library.sideload.flatpak.count_one")
        } else {
            t_args(
                "library.sideload.flatpak.count_other",
                &[("count", &count.to_string())],
            )
        };
        let footer = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_1p5()
            .border_t_1()
            .border_color(c.hairline)
            .child(muted_xs(count_label, cx));

        v_flex()
            .id("sideload-desktop-apps-picker")
            .debug_selector(|| "sideload-desktop-apps-picker".into())
            .w_full()
            .rounded(rems(0.75))
            .bg(c.secondary.opacity(0.35))
            .border_1()
            .border_color(c.hairline)
            .overflow_hidden()
            .child(toolbar)
            .child(body)
            .child(footer)
            .into_any_element()
    }

    pub(super) fn render_desktop_apps_section(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        match &self.s.desktop_apps.state {
            DesktopAppsLoadState::Idle | DesktopAppsLoadState::Loading => h_flex()
                .id("sideload-desktop-apps-loading")
                .w_full()
                .items_center()
                .gap_2()
                .px_3()
                .py_3()
                .rounded(rems(0.75))
                .bg(c.secondary.opacity(0.35))
                .border_1()
                .border_color(c.hairline)
                .child(Spinner::new().small())
                .child(muted_xs(t("library.sideload.desktop_apps.loading"), cx))
                .into_any_element(),
            DesktopAppsLoadState::HostBlocked => self.render_desktop_apps_blocked(cx),
            DesktopAppsLoadState::Unavailable => div()
                .id("sideload-desktop-apps-unavailable")
                .w_full()
                .px_3()
                .py_3()
                .rounded(rems(0.75))
                .bg(c.secondary.opacity(0.35))
                .border_1()
                .border_color(c.hairline)
                .child(muted_xs(t("library.sideload.desktop_apps.empty"), cx))
                .into_any_element(),
            DesktopAppsLoadState::Error(msg) => {
                let msg = msg.clone();
                let retry = outline_btn(
                    "desktop-apps-retry",
                    t("library.sideload.flatpak.refresh"),
                    cx.listener(|this, _, w, cx| this.refresh_desktop_apps(w, cx)),
                )
                .with_size(Size::XSmall)
                .with_icon(IconName::RefreshCw);
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(danger_banner("sideload-desktop-apps-error", msg, cx))
                    .child(h_flex().justify_end().child(retry))
                    .into_any_element()
            }
            DesktopAppsLoadState::Ready(apps) => {
                let query = text(&self.desktop_apps_search, cx);
                let total = apps.len();
                let count = filter_apps(apps, &query, self.s.desktop_apps.show_all).len();
                self.render_desktop_apps_ready(total, count, window, cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, name: &str, is_game: bool, terminal: bool) -> InstalledDesktopApp {
        InstalledDesktopApp {
            desktop_id: id.into(),
            name: name.into(),
            comment: Some(format!("{name} comment")),
            exec_program: name.to_lowercase(),
            exec_args: vec![],
            try_exec: None,
            working_dir: None,
            terminal,
            icon_ref: Some(format!("xdg-icon:{}", name.to_lowercase())),
            icon_path: None,
            categories: if is_game {
                vec!["Game".into()]
            } else {
                vec!["Utility".into()]
            },
            is_game,
            is_emulator: false,
        }
    }

    #[test]
    fn filters_games_by_default_and_shows_all_when_enabled() {
        let apps = vec![
            sample("stk.desktop", "SuperTuxKart", true, false),
            sample("nethack.desktop", "NetHack", true, true),
            sample("calc.desktop", "Calculator", false, false),
        ];
        assert_eq!(filter_apps(&apps, "", false).len(), 2);
        assert_eq!(filter_apps(&apps, "", true).len(), 3);
        assert_eq!(filter_apps(&apps, "calc", false).len(), 0);
        assert_eq!(filter_apps(&apps, "calc", true).len(), 1);
        assert_eq!(filter_apps(&apps, "hack", false).len(), 1);
    }

    #[test]
    fn converts_desktop_app_preserving_icon_ref_and_terminal() {
        let app = sample("nethack.desktop", "NetHack", true, true);
        let sideload = to_sideload_app(&app);
        assert_eq!(
            sideload.desktop_entry_id.as_deref(),
            Some("nethack.desktop")
        );
        assert!(sideload.terminal);
        assert_eq!(sideload.icon_art.as_deref(), Some("xdg-icon:nethack"));
        assert_eq!(sideload.command.as_deref(), Some("nethack"));
    }
}
