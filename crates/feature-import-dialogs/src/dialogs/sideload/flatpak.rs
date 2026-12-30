//! Flatpak application picker tab for [`SideloadDialog`] (Linux only).
//!
//! Queries installed Flatpaks off the UI thread via
//! `irori_core_io::flatpak::list_installed_apps`, supports instant search and
//! refresh, collapses to a compact selected-app card after picking, and gives
//! actionable guidance when Irori's own Flatpak lacks host-spawn permission.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, ElementId, Focusable as _, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task, Window, div, px, rems,
    size,
};
use irori_core_io::flatpak::{FLATPAK_HOST_OVERRIDE_CMD, FlatpakHostState, InstalledFlatpak};
use irori_ui::components::{Pill, PillTone, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::sideload::SideloadPlatform;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_strong, icon_halo};
use irori_ui::theme::UiColors;
use irori_ui::tooltip::plain as plain_tooltip;

use crate::dialogs::{CapsuleBtnExt as _, ghost_btn, icon_btn, muted_xs, outline_btn, text};

use super::SideloadDialog;
use super::helpers::{cap_input, danger_banner, env_placeholder, path_str, set_input};

const FLATPAK_ROW_REMS: f32 = 2.95;
const MAX_VISIBLE_ROWS: usize = 4;

#[derive(Debug, Clone, Default)]
pub(super) enum FlatpakLoadState {
    #[default]
    Idle,
    Loading,
    Ready(Vec<InstalledFlatpak>),
    HostBlocked,
    Unavailable,
    Error(SharedString),
}

#[derive(Default)]
pub(super) struct FlatpakPickerState {
    pub(super) state: FlatpakLoadState,
    pub(super) selected: Option<InstalledFlatpak>,
    pub(super) choosing: bool,
    pub(super) copied: bool,
    pub(super) last_autofilled_title: Option<String>,
    pub(super) last_autofilled_icon: Option<String>,
    pub(super) row_sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    pub(super) sized_for: (usize, Pixels),
    pub(super) _load_task: Option<Task<()>>,
}

pub(super) fn selected_from_existing(
    existing: &irori_ui::store_ports::sideload::SideloadApp,
) -> Option<InstalledFlatpak> {
    let app_id = existing.flatpak_id.as_ref()?;
    Some(InstalledFlatpak {
        app_id: app_id.clone(),
        name: existing.title.clone(),
        version: String::new(),
        origin: String::new(),
        icon_path: existing.icon_art.as_deref().map(std::path::PathBuf::from),
        is_game: true,
    })
}

/// Filter installed Flatpaks case-insensitively by display name, app ID, or origin.
pub(super) fn filter_apps<'a>(
    apps: &'a [InstalledFlatpak],
    query: &str,
) -> Vec<&'a InstalledFlatpak> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return apps.iter().collect();
    }
    apps.iter()
        .filter(|app| {
            app.name.to_ascii_lowercase().contains(&q)
                || app.app_id.to_ascii_lowercase().contains(&q)
                || app.origin.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

/// Whether a text field should be auto-populated by a Flatpak pick without
/// clobbering manual edits the user typed.
pub(super) fn should_autofill(current: &str, last_autofilled: Option<&str>) -> bool {
    let cur = current.trim();
    cur.is_empty() || last_autofilled.is_some_and(|prev| prev == cur)
}

/// Format a Flatpak version string compactly, prefixing `v` only when absent.
pub(super) fn format_version(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('v') || trimmed.starts_with('V') {
        Some(trimmed.to_string())
    } else {
        Some(format!("v{trimmed}"))
    }
}

/// Secondary origin/version metadata shown in the row tooltip alongside the
/// inline right-aligned metadata so truncated values remain readable.
pub(super) fn row_tooltip(app: &InstalledFlatpak) -> Option<SharedString> {
    match (app.origin.trim(), format_version(&app.version)) {
        ("", None) => None,
        (origin, None) => Some(origin.to_string().into()),
        ("", Some(version)) => Some(version.into()),
        (origin, Some(version)) => Some(format!("{origin} · {version}").into()),
    }
}

pub(super) fn working_dir_placeholder(app_id: Option<&str>) -> SharedString {
    match app_id {
        Some(id) if !id.trim().is_empty() => format!("~/.var/app/{}", id.trim()).into(),
        _ => "~/.var/app/<app-id>".into(),
    }
}

fn app_icon_thumb(app: &InstalledFlatpak, window: &Window, cx: &mut gpui_kit::App) -> AnyElement {
    let c = UiColors::of(cx);
    if let Some(path) = &app.icon_path {
        let width_px = physical_width(rems(2.0), window);
        let raw = path.to_string_lossy();
        if let Some(img) = art_img(raw.as_ref(), width_px, true, cx) {
            return div()
                .size(rems(2.0))
                .flex_shrink_0()
                .rounded(rems(0.45))
                .overflow_hidden()
                .child(img.size_full().object_fit(ObjectFit::Contain))
                .into_any_element();
        }
    }
    icon_halo(IconName::Package, c.primary, rems(2.0), cx).into_any_element()
}

impl SideloadDialog {
    pub(super) fn enter_flatpak_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.s.flatpak_mode {
            self.leave_ms_store_mode();
            self.s.flatpak_mode = true;
            self.s.emulated = false;
            self.s.rom_auto_switched = None;
            self.platform = SideloadPlatform::Linux;
            self.error = None;
            self.s.flatpak.choosing = self.s.flatpak.selected.is_none();
            let ph = env_placeholder(SideloadPlatform::Linux);
            self.env_vars
                .update(cx, |s, cx| s.set_placeholder(ph, window, cx));
            let arg_ph = t("library.sideload.placeholder.flatpak_args");
            self.arguments
                .update(cx, |s, cx| s.set_placeholder(arg_ph, window, cx));
            let cwd_ph = working_dir_placeholder(
                self.s.flatpak.selected.as_ref().map(|a| a.app_id.as_str()),
            );
            self.working_dir
                .update(cx, |s, cx| s.set_placeholder(cwd_ph, window, cx));
            self.ensure_flatpak_loaded(window, cx);
            if self.s.flatpak.choosing {
                self.flatpak_search.focus_handle(cx).focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn leave_flatpak_mode(
        &mut self,
        next: SideloadPlatform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.s.flatpak_mode {
            self.s.flatpak_mode = false;
            let arg_ph = t("library.sideload.placeholder.arguments");
            self.arguments
                .update(cx, |s, cx| s.set_placeholder(arg_ph, window, cx));
        }
        let ph = env_placeholder(next);
        self.env_vars
            .update(cx, |s, cx| s.set_placeholder(ph, window, cx));
    }

    pub(super) fn ensure_flatpak_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.s.flatpak.state, FlatpakLoadState::Idle) {
            self.refresh_flatpak_apps(window, cx);
        }
    }

    pub(super) fn refresh_flatpak_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        self.s.flatpak.state = FlatpakLoadState::Loading;
        self.s.flatpak.copied = false;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            irori_core_io::flatpak::list_installed_apps().await
        });
        self.s.flatpak._load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, _, cx| {
                this.s.flatpak.state = match result {
                    Ok(FlatpakHostState::Ready(apps)) => {
                        if let Some(sel) = &mut this.s.flatpak.selected
                            && let Some(fresh) = apps.iter().find(|a| a.app_id == sel.app_id)
                        {
                            *sel = fresh.clone();
                        }
                        FlatpakLoadState::Ready(apps)
                    }
                    Ok(FlatpakHostState::HostSpawnBlocked) => FlatpakLoadState::HostBlocked,
                    Ok(FlatpakHostState::Unavailable) => FlatpakLoadState::Unavailable,
                    Err(e) => FlatpakLoadState::Error(format!("{e:#}").into()),
                };
                cx.notify();
            }) {
                tracing::debug!("sideload dialog closed before Flatpak list resolved: {e:#}");
            }
        }));
    }

    pub(super) fn select_flatpak_app(
        &mut self,
        app: InstalledFlatpak,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cur_title = text(&self.title, cx);
        if should_autofill(&cur_title, self.s.flatpak.last_autofilled_title.as_deref()) {
            set_input(&self.title, app.name.clone(), window, cx);
            self.s.flatpak.last_autofilled_title = Some(app.name.clone());
            self.schedule_auto_match(window, cx);
        }
        let cur_icon = text(&self.icon, cx);
        if should_autofill(&cur_icon, self.s.flatpak.last_autofilled_icon.as_deref()) {
            let next_icon = app.icon_path.as_deref().map(path_str).unwrap_or_default();
            set_input(&self.icon, next_icon.clone(), window, cx);
            self.s.flatpak.last_autofilled_icon = (!next_icon.is_empty()).then_some(next_icon);
        }
        let cwd_ph = working_dir_placeholder(Some(&app.app_id));
        self.working_dir
            .update(cx, |s, cx| s.set_placeholder(cwd_ph, window, cx));
        self.s.flatpak.selected = Some(app);
        self.s.flatpak.choosing = false;
        self.error = None;
        cx.notify();
    }

    pub(super) fn switch_flatpak_to_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_flatpak_mode(SideloadPlatform::Linux, window, cx);
        self.platform = SideloadPlatform::Linux;
        self.s.emulated = false;
        self.more = true;
        self.error = None;
        self.command.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn existing_flatpak_ids(&self, cx: &gpui_kit::App) -> HashSet<String> {
        let editing = self.editing.as_deref();
        crate::sideload_store(cx)
            .map(|store| {
                store
                    .games()
                    .into_iter()
                    .filter(|g| Some(g.app_name.as_str()) != editing)
                    .filter_map(|g| g.flatpak_app_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn render_selected_flatpak_card(
        &self,
        app: &InstalledFlatpak,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (c, strong) = (UiColors::of(cx), hairline_strong(cx));
        let change = outline_btn(
            "flatpak-change",
            t("library.sideload.flatpak.change"),
            cx.listener(|this, _, w, cx| {
                this.s.flatpak.choosing = true;
                this.ensure_flatpak_loaded(w, cx);
                this.flatpak_search.focus_handle(cx).focus(w, cx);
                cx.notify();
            }),
        )
        .with_size(Size::XSmall);
        let version = format_version(&app.version);
        let origin = (!app.origin.trim().is_empty()).then(|| app.origin.trim().to_string());
        h_flex()
            .id("sideload-flatpak-selected")
            .debug_selector(|| "sideload-flatpak-selected".into())
            .w_full()
            .items_center()
            .gap_2p5()
            .px_3()
            .py_2()
            .rounded(rems(0.75))
            .bg(c.secondary.opacity(0.5))
            .border_1()
            .border_color(strong)
            .child(app_icon_thumb(app, window, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(c.fg)
                            .truncate()
                            .child(app.name.clone()),
                    )
                    .child(muted_xs(app.app_id.clone().into(), cx).truncate()),
            )
            .when(version.is_some() || origin.is_some(), |r| {
                r.child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .when_some(version, |m, v| m.child(muted_xs(v.into(), cx)))
                        .when_some(origin, |m, o| m.child(Pill::neutral(o.into()))),
                )
            })
            .child(change)
            .into_any_element()
    }

    fn render_flatpak_rows(
        &self,
        range: Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let FlatpakLoadState::Ready(apps) = &self.s.flatpak.state else {
            return Vec::new();
        };
        let query = text(&self.flatpak_search, cx);
        let filtered = filter_apps(apps, &query);
        let existing = self.existing_flatpak_ids(cx);
        let selected_id = self.s.flatpak.selected.as_ref().map(|s| s.app_id.as_str());
        let c = UiColors::of(cx);
        let hover = c.secondary.opacity(0.65);

        range
            .filter_map(|ix| filtered.get(ix).copied().map(|app| (ix, app)))
            .map(|(ix, app)| {
                let is_selected = selected_id == Some(app.app_id.as_str());
                let in_library = existing.contains(&app.app_id);
                let tip = row_tooltip(app);
                let version = format_version(&app.version);
                let origin = (!app.origin.trim().is_empty()).then(|| app.origin.trim().to_string());
                let picked = app.clone();
                let mut row = h_flex()
                    .id(ElementId::Name(format!("flatpak-row-{ix}").into()))
                    .w_full()
                    .h(rems(FLATPAK_ROW_REMS))
                    .items_center()
                    .gap_2p5()
                    .px_3()
                    .border_b_1()
                    .border_color(c.hairline.opacity(0.6))
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .when(is_selected, |el| el.bg(c.primary.opacity(0.12)))
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.select_flatpak_app(picked.clone(), w, cx);
                    }))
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
                                            .text_sm()
                                            .font_medium()
                                            .text_color(c.fg)
                                            .truncate()
                                            .child(app.name.clone()),
                                    )
                                    .when(in_library, |r| {
                                        r.child(Pill::tonal(
                                            t("library.sideload.flatpak.in_library"),
                                            PillTone::Success,
                                        ))
                                    }),
                            )
                            .child(muted_xs(app.app_id.clone().into(), cx).truncate()),
                    )
                    .when(version.is_some() || origin.is_some(), |r| {
                        r.child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1p5()
                                .when_some(version, |m, v| m.child(muted_xs(v.into(), cx)))
                                .when_some(origin, |m, o| m.child(Pill::neutral(o.into()))),
                        )
                    })
                    .when(is_selected, |r| {
                        r.child(
                            Icon::new(IconName::Check)
                                .small()
                                .flex_shrink_0()
                                .text_color(c.primary),
                        )
                    });
                if let Some(tip) = tip {
                    row = row.tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx));
                }
                row.into_any_element()
            })
            .collect()
    }

    fn render_flatpak_blocked(
        &self,
        use_cmd_btn: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let copy_lbl = if self.s.flatpak.copied {
            t("library.sideload.flatpak.copied")
        } else {
            t("library.sideload.flatpak.copy_command")
        };
        let copy_btn = outline_btn(
            "flatpak-copy-override",
            copy_lbl,
            cx.listener(|this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    FLATPAK_HOST_OVERRIDE_CMD.to_string(),
                ));
                this.s.flatpak.copied = true;
                cx.notify();
            }),
        )
        .with_size(Size::XSmall)
        .with_icon(if self.s.flatpak.copied {
            IconName::Check
        } else {
            IconName::Copy
        });
        v_flex()
            .id("sideload-flatpak-blocked")
            .debug_selector(|| "sideload-flatpak-blocked".into())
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
                    .child(t("library.sideload.flatpak.host_blocked_title")),
            )
            .child(muted_xs(
                t("library.sideload.flatpak.host_blocked_body"),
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
            .child(h_flex().justify_end().child(use_cmd_btn))
            .into_any_element()
    }

    fn render_flatpak_ready(
        &mut self,
        total: usize,
        count: usize,
        use_cmd_btn: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let row_h = window.rem_size() * FLATPAK_ROW_REMS;
        if self.s.flatpak.sized_for != (count, row_h) {
            self.s.flatpak.row_sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.s.flatpak.sized_for = (count, row_h);
        }
        let refresh_btn = icon_btn(
            ElementId::Name("flatpak-refresh".into()),
            IconName::RefreshCw,
            t("library.sideload.flatpak.refresh"),
            cx.listener(|this, _, w, cx| this.refresh_flatpak_apps(w, cx)),
        )
        .with_size(Size::Small);
        let search_bar = h_flex()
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
                    .child(cap_input(&self.flatpak_search, window, cx)),
            )
            .child(refresh_btn);
        let body: AnyElement = if count == 0 {
            let empty_msg = if total == 0 {
                t("library.sideload.flatpak.empty")
            } else {
                t("library.sideload.flatpak.no_match")
            };
            div()
                .w_full()
                .px_3()
                .py_4()
                .child(muted_xs(empty_msg, cx))
                .into_any_element()
        } else {
            let list_h = rems((count.min(MAX_VISIBLE_ROWS) as f32) * FLATPAK_ROW_REMS);
            v_virtual_list(
                cx.entity(),
                "sideload-flatpak-list",
                self.s.flatpak.row_sizes.clone(),
                |this, range, window, cx| this.render_flatpak_rows(range, window, cx),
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
            .child(muted_xs(count_label, cx))
            .child(use_cmd_btn);
        v_flex()
            .id("sideload-flatpak-picker")
            .debug_selector(|| "sideload-flatpak-picker".into())
            .w_full()
            .rounded(rems(0.75))
            .bg(c.secondary.opacity(0.35))
            .border_1()
            .border_color(c.hairline)
            .overflow_hidden()
            .child(search_bar)
            .child(body)
            .child(footer)
            .into_any_element()
    }

    pub(super) fn render_flatpak_section(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(selected) = self.s.flatpak.selected.clone()
            && !self.s.flatpak.choosing
        {
            return self.render_selected_flatpak_card(&selected, window, cx);
        }
        let c = UiColors::of(cx);
        let use_cmd_btn = ghost_btn(
            "flatpak-use-command",
            t("library.sideload.flatpak.use_command"),
            cx.listener(|this, _, w, cx| this.switch_flatpak_to_command(w, cx)),
        )
        .with_size(Size::XSmall)
        .into_any_element();

        match &self.s.flatpak.state {
            FlatpakLoadState::Idle | FlatpakLoadState::Loading => h_flex()
                .id("sideload-flatpak-loading")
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
                .child(muted_xs(t("library.sideload.flatpak.loading"), cx))
                .into_any_element(),
            FlatpakLoadState::HostBlocked => self.render_flatpak_blocked(use_cmd_btn, cx),
            FlatpakLoadState::Unavailable => h_flex()
                .id("sideload-flatpak-unavailable")
                .debug_selector(|| "sideload-flatpak-unavailable".into())
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_2p5()
                .rounded(rems(0.75))
                .bg(c.secondary.opacity(0.35))
                .border_1()
                .border_color(c.hairline)
                .child(muted_xs(t("library.sideload.flatpak.unavailable"), cx))
                .child(use_cmd_btn)
                .into_any_element(),
            FlatpakLoadState::Error(msg) => {
                let msg = msg.clone();
                let retry = outline_btn(
                    "flatpak-retry",
                    t("library.sideload.flatpak.refresh"),
                    cx.listener(|this, _, w, cx| this.refresh_flatpak_apps(w, cx)),
                )
                .with_size(Size::XSmall)
                .with_icon(IconName::RefreshCw);
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(danger_banner("sideload-flatpak-error", msg, cx))
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(use_cmd_btn)
                            .child(retry),
                    )
                    .into_any_element()
            }
            FlatpakLoadState::Ready(apps) => {
                let query = text(&self.flatpak_search, cx);
                let total = apps.len();
                let count = filter_apps(apps, &query).len();
                self.render_flatpak_ready(total, count, use_cmd_btn, window, cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_apps() -> Vec<InstalledFlatpak> {
        vec![
            InstalledFlatpak {
                app_id: "org.prismlauncher.PrismLauncher".into(),
                name: "Prism Launcher".into(),
                version: "9.4".into(),
                origin: "flathub".into(),
                icon_path: None,
                is_game: true,
            },
            InstalledFlatpak {
                app_id: "com.hypixel.Hytale".into(),
                name: "Hytale".into(),
                version: "".into(),
                origin: "local".into(),
                icon_path: None,
                is_game: true,
            },
        ]
    }

    #[test]
    fn filters_flatpaks_by_name_id_and_origin() {
        let apps = sample_apps();
        assert_eq!(filter_apps(&apps, "").len(), 2);
        assert_eq!(filter_apps(&apps, "prism").len(), 1);
        assert_eq!(filter_apps(&apps, "hypixel").len(), 1);
        assert_eq!(filter_apps(&apps, "FLATHUB").len(), 1);
        assert!(filter_apps(&apps, "steam").is_empty());
    }

    #[test]
    fn autofill_respects_manual_user_edits() {
        assert!(should_autofill("", None));
        assert!(should_autofill("Prism Launcher", Some("Prism Launcher")));
        assert!(!should_autofill("My Custom Name", Some("Prism Launcher")));
        assert!(!should_autofill("My Custom Name", None));
    }

    #[test]
    fn formats_origin_and_version_tooltips() {
        let apps = sample_apps();
        assert_eq!(row_tooltip(&apps[0]).as_deref(), Some("flathub · v9.4"));
        assert_eq!(row_tooltip(&apps[1]).as_deref(), Some("local"));
    }
}
