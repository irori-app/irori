//! Microsoft Store / UWP / MSIX application picker tab for [`SideloadDialog`]
//! (Windows only, testable offline everywhere).
//!
//! Queries installed Microsoft Store apps off the UI thread via
//! `SideloadPort::list_ms_store_apps`, supports instant search and refresh,
//! collapses to a compact selected-app card after picking, marks apps already
//! in the library (both Xbox app auto-detected games and sideloaded Store apps),
//! and populates title, local package art, and metadata auto-match.

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Focusable as _, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Task, Window, div, px, rems, size,
};
use irori_core::Runner;
use irori_ui::components::{Pill, PillTone, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::store_ports::sideload::{MsStoreApp, SideloadApp, SideloadPlatform};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_strong, icon_halo};
use irori_ui::theme::UiColors;
use irori_ui::tooltip::plain as plain_tooltip;

use crate::dialogs::{CapsuleBtnExt as _, icon_btn, muted_xs, outline_btn, text};

use super::SideloadDialog;
use super::flatpak::{format_version, should_autofill};
use super::helpers::{cap_input, env_placeholder, path_str, set_input};

const ROW_REMS: f32 = 2.95;
const MAX_VISIBLE_ROWS: usize = 4;

#[derive(Debug, Clone, Default)]
pub(super) enum MsStoreLoadState {
    #[default]
    Idle,
    Loading,
    Ready(Vec<MsStoreApp>),
}

#[derive(Default)]
pub(super) struct MsStorePickerState {
    pub(super) state: MsStoreLoadState,
    pub(super) selected: Option<MsStoreApp>,
    pub(super) choosing: bool,
    pub(super) last_autofilled_title: Option<String>,
    pub(super) last_autofilled_icon: Option<String>,
    pub(super) last_autofilled_cover: Option<String>,
    pub(super) last_autofilled_bg: Option<String>,
    pub(super) row_sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    pub(super) sized_for: (usize, Pixels),
    pub(super) _load_task: Option<Task<()>>,
}

/// Build the initial selected [`MsStoreApp`] stub when editing an existing
/// sideloaded Microsoft Store entry.
pub(super) fn selected_from_existing(existing: &SideloadApp) -> Option<MsStoreApp> {
    let aumid = existing.ms_store_aumid.as_ref()?;
    let family_name = aumid.split_once('!').map_or("", |(f, _)| f).to_string();
    Some(MsStoreApp {
        aumid: aumid.clone(),
        family_name,
        title: existing.title.clone(),
        publisher: existing.developer.clone(),
        version: None,
        install_dir: existing.install_folder.clone().unwrap_or_default(),
        executable: existing
            .executable
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned()),
        store_id: None,
        icon_path: existing.icon_art.as_deref().map(PathBuf::from),
        square_art: existing.cover_art.as_deref().map(PathBuf::from),
        wide_art: existing.background_art.as_deref().map(PathBuf::from),
        is_game: true,
    })
}

/// Apply the selected Microsoft Store app's fields onto a collected
/// [`SideloadApp`] before validation and saving.
pub(super) fn apply_selected(app: &mut SideloadApp, selected: Option<&MsStoreApp>) {
    app.platform = SideloadPlatform::Windows;
    app.ms_store_aumid = selected.map(|s| s.aumid.clone());
    app.executable = selected.and_then(|s| s.executable.as_deref().map(PathBuf::from));
    app.install_folder = selected
        .filter(|s| !s.install_dir.as_os_str().is_empty())
        .map(|s| s.install_dir.clone());
    app.launcher_args.clear();
    app.launch_link = None;
    app.command = None;
    app.flatpak_id = None;
    app.remote_path_hint = None;
}

/// Filter installed Microsoft Store apps case-insensitively by title,
/// publisher, package family name, or AUMID.
pub(super) fn filter_apps<'a>(apps: &'a [MsStoreApp], query: &str) -> Vec<&'a MsStoreApp> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return apps.iter().collect();
    }
    apps.iter()
        .filter(|app| {
            app.title.to_ascii_lowercase().contains(&q)
                || app
                    .publisher
                    .as_deref()
                    .is_some_and(|p| p.to_ascii_lowercase().contains(&q))
                || app.family_name.to_ascii_lowercase().contains(&q)
                || app.aumid.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

/// Secondary publisher/version metadata shown in row tooltips.
pub(super) fn row_tooltip(app: &MsStoreApp) -> Option<SharedString> {
    let publisher = app.publisher.as_deref().map(str::trim).unwrap_or("");
    let version = app.version.as_deref().and_then(format_version);
    match (publisher, version) {
        ("", None) => None,
        (p, None) => Some(p.to_string().into()),
        ("", Some(v)) => Some(v.into()),
        (p, Some(v)) => Some(format!("{p} · {v}").into()),
    }
}

fn app_icon_thumb(app: &MsStoreApp, window: &Window, cx: &mut gpui_kit::App) -> AnyElement {
    let c = UiColors::of(cx);
    let art_path = app.icon_path.as_ref().or(app.square_art.as_ref());
    if let Some(path) = art_path {
        let width_px = physical_width(rems(2.0), window);
        let raw = path.to_string_lossy();
        if let Some(img) = art_img(raw.as_ref(), width_px, true, cx) {
            return div()
                .size(rems(2.0))
                .flex_shrink_0()
                .rounded(rems(0.4))
                .overflow_hidden()
                .bg(c.secondary.opacity(0.6))
                .child(img.size_full().object_fit(ObjectFit::Contain))
                .into_any_element();
        }
    }
    icon_halo(IconName::Store, c.info, rems(2.0), cx).into_any_element()
}

impl SideloadDialog {
    pub(super) fn enter_ms_store_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.s.ms_store_mode {
            self.leave_flatpak_mode(SideloadPlatform::Windows, window, cx);
            self.s.ms_store_mode = true;
            self.s.emulated = false;
            self.s.rom_auto_switched = None;
            self.platform = SideloadPlatform::Windows;
            self.error = None;
            self.s.ms_store.choosing = self.s.ms_store.selected.is_none();
            let ph = env_placeholder(SideloadPlatform::Windows);
            self.env_vars
                .update(cx, |s, cx| s.set_placeholder(ph, window, cx));
            self.ensure_ms_store_loaded(window, cx);
            if self.s.ms_store.choosing {
                self.ms_store_search.focus_handle(cx).focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn leave_ms_store_mode(&mut self) {
        self.s.ms_store_mode = false;
    }

    pub(super) fn ensure_ms_store_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.s.ms_store.state, MsStoreLoadState::Idle) {
            self.refresh_ms_store_apps(window, cx);
        }
    }

    pub(super) fn refresh_ms_store_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = crate::sideload_store(cx) else {
            self.s.ms_store.state = MsStoreLoadState::Ready(Vec::new());
            cx.notify();
            return;
        };
        self.s.ms_store.state = MsStoreLoadState::Loading;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            irori_core::task::spawn_blocking(move || store.list_ms_store_apps())
                .await
                .map_err(anyhow::Error::from)
        });
        self.s.ms_store._load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, _, cx| {
                let apps = result.unwrap_or_default();
                if let Some(sel) = &mut this.s.ms_store.selected
                    && let Some(fresh) = apps
                        .iter()
                        .find(|a| a.aumid.eq_ignore_ascii_case(&sel.aumid))
                {
                    *sel = fresh.clone();
                }
                this.s.ms_store.state = MsStoreLoadState::Ready(apps);
                cx.notify();
            }) {
                tracing::debug!(
                    "sideload dialog closed before Microsoft Store list resolved: {e:#}"
                );
            }
        }));
    }

    pub(super) fn select_ms_store_app(
        &mut self,
        app: MsStoreApp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cur_title = text(&self.title, cx);
        if should_autofill(&cur_title, self.s.ms_store.last_autofilled_title.as_deref()) {
            set_input(&self.title, app.title.clone(), window, cx);
            self.s.ms_store.last_autofilled_title = Some(app.title.clone());
            self.schedule_auto_match(window, cx);
        }
        let cur_icon = text(&self.icon, cx);
        if should_autofill(&cur_icon, self.s.ms_store.last_autofilled_icon.as_deref()) {
            let next_icon = app.icon_path.as_deref().map(path_str).unwrap_or_default();
            set_input(&self.icon, next_icon.clone(), window, cx);
            self.s.ms_store.last_autofilled_icon = (!next_icon.is_empty()).then_some(next_icon);
        }
        let cur_cover = text(&self.cover, cx);
        if should_autofill(&cur_cover, self.s.ms_store.last_autofilled_cover.as_deref()) {
            let next_cover = app.square_art.as_deref().map(path_str).unwrap_or_default();
            set_input(&self.cover, next_cover.clone(), window, cx);
            self.s.ms_store.last_autofilled_cover = (!next_cover.is_empty()).then_some(next_cover);
        }
        let cur_bg = text(&self.background, cx);
        if should_autofill(&cur_bg, self.s.ms_store.last_autofilled_bg.as_deref()) {
            let next_bg = app.wide_art.as_deref().map(path_str).unwrap_or_default();
            set_input(&self.background, next_bg.clone(), window, cx);
            self.s.ms_store.last_autofilled_bg = (!next_bg.is_empty()).then_some(next_bg);
        }
        if let Some(pub_name) = app.publisher.as_deref().filter(|p| !p.trim().is_empty())
            && text(&self.publisher, cx).is_empty()
        {
            set_input(&self.publisher, pub_name.to_string(), window, cx);
        }
        self.s.ms_store.selected = Some(app);
        self.s.ms_store.choosing = false;
        self.error = None;
        cx.notify();
    }

    /// Lowercased AUMIDs and Xbox package family names already in the library
    /// (both sideloaded Microsoft Store entries and auto-detected Xbox games).
    fn existing_ms_store_keys(&self, cx: &gpui_kit::App) -> (HashSet<String>, HashSet<String>) {
        let editing = self.editing.as_deref();
        let mut aumids = HashSet::new();
        let mut families = HashSet::new();
        if let Some(store) = crate::sideload_store(cx) {
            for g in store.games() {
                if Some(g.app_name.as_str()) == editing {
                    continue;
                }
                if let Some(aumid) = &g.ms_store_aumid {
                    aumids.insert(aumid.to_ascii_lowercase());
                }
            }
        }
        let snapshot = &models(cx).library.read(cx).snapshot;
        for g in snapshot.all_games() {
            if g.runner() == Runner::Launchers
                && let Some(family) = g.app_name.strip_prefix("xbox:")
            {
                families.insert(family.to_ascii_lowercase());
            }
        }
        (aumids, families)
    }

    fn render_selected_ms_store_card(
        &self,
        app: &MsStoreApp,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (c, strong) = (UiColors::of(cx), hairline_strong(cx));
        let change = outline_btn(
            "ms-store-change",
            t("library.sideload.flatpak.change"),
            cx.listener(|this, _, w, cx| {
                this.s.ms_store.choosing = true;
                this.ensure_ms_store_loaded(w, cx);
                this.ms_store_search.focus_handle(cx).focus(w, cx);
                cx.notify();
            }),
        )
        .with_size(Size::XSmall);
        let version = app.version.as_deref().and_then(format_version);
        let publisher = app
            .publisher
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        h_flex()
            .id("sideload-ms-store-selected")
            .debug_selector(|| "sideload-ms-store-selected".into())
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
                            .child(app.title.clone()),
                    )
                    .child(muted_xs(app.aumid.clone().into(), cx).truncate()),
            )
            .when(version.is_some() || publisher.is_some(), |r| {
                r.child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .when_some(version, |m, v| m.child(muted_xs(v.into(), cx)))
                        .when_some(publisher, |m, p| m.child(Pill::neutral(p.into()))),
                )
            })
            .child(change)
            .into_any_element()
    }

    fn render_ms_store_rows(
        &self,
        range: Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let MsStoreLoadState::Ready(apps) = &self.s.ms_store.state else {
            return Vec::new();
        };
        let query = text(&self.ms_store_search, cx);
        let filtered = filter_apps(apps, &query);
        let (existing_aumids, existing_families) = self.existing_ms_store_keys(cx);
        let selected_aumid = self.s.ms_store.selected.as_ref().map(|s| s.aumid.as_str());
        let c = UiColors::of(cx);
        let hover = c.secondary.opacity(0.65);

        range
            .filter_map(|ix| filtered.get(ix).copied().map(|app| (ix, app)))
            .map(|(ix, app)| {
                let is_selected =
                    selected_aumid.is_some_and(|s| s.eq_ignore_ascii_case(&app.aumid));
                let in_library = existing_aumids.contains(&app.aumid.to_ascii_lowercase())
                    || existing_families.contains(&app.family_name.to_ascii_lowercase());
                let tip = row_tooltip(app);
                let version = app.version.as_deref().and_then(format_version);
                let publisher = app
                    .publisher
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let picked = app.clone();
                let mut row = h_flex()
                    .id(ElementId::Name(format!("ms-store-row-{ix}").into()))
                    .w_full()
                    .h(rems(ROW_REMS))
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
                        this.select_ms_store_app(picked.clone(), w, cx);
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
                                            .child(app.title.clone()),
                                    )
                                    .when(in_library, |r| {
                                        r.child(Pill::tonal(
                                            t("library.sideload.flatpak.in_library"),
                                            PillTone::Success,
                                        ))
                                    }),
                            )
                            .child(muted_xs(app.family_name.clone().into(), cx).truncate()),
                    )
                    .when(version.is_some() || publisher.is_some(), |r| {
                        r.child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1p5()
                                .when_some(version, |m, v| m.child(muted_xs(v.into(), cx)))
                                .when_some(publisher, |m, p| m.child(Pill::neutral(p.into()))),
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

    fn render_ms_store_ready(
        &mut self,
        total: usize,
        count: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let row_h = window.rem_size() * ROW_REMS;
        if self.s.ms_store.sized_for != (count, row_h) {
            self.s.ms_store.row_sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.s.ms_store.sized_for = (count, row_h);
        }
        let refresh_btn = icon_btn(
            ElementId::Name("ms-store-refresh".into()),
            IconName::RefreshCw,
            t("library.sideload.flatpak.refresh"),
            cx.listener(|this, _, w, cx| this.refresh_ms_store_apps(w, cx)),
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
                    .child(cap_input(&self.ms_store_search, window, cx)),
            )
            .child(refresh_btn);
        let body: AnyElement = if count == 0 {
            let empty_msg = if total == 0 {
                t("library.sideload.ms_store.empty")
            } else {
                t("library.sideload.ms_store.no_match")
            };
            div()
                .w_full()
                .px_3()
                .py_4()
                .child(muted_xs(empty_msg, cx))
                .into_any_element()
        } else {
            let list_h = rems((count.min(MAX_VISIBLE_ROWS) as f32) * ROW_REMS);
            v_virtual_list(
                cx.entity(),
                "sideload-ms-store-list",
                self.s.ms_store.row_sizes.clone(),
                |this, range, window, cx| this.render_ms_store_rows(range, window, cx),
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
            .id("sideload-ms-store-picker")
            .debug_selector(|| "sideload-ms-store-picker".into())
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

    pub(super) fn render_ms_store_section(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(selected) = self.s.ms_store.selected.clone()
            && !self.s.ms_store.choosing
        {
            return self.render_selected_ms_store_card(&selected, window, cx);
        }
        let c = UiColors::of(cx);
        match &self.s.ms_store.state {
            MsStoreLoadState::Idle | MsStoreLoadState::Loading => h_flex()
                .id("sideload-ms-store-loading")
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
                .child(muted_xs(t("library.sideload.ms_store.loading"), cx))
                .into_any_element(),
            MsStoreLoadState::Ready(apps) => {
                let query = text(&self.ms_store_search, cx);
                let total = apps.len();
                let count = filter_apps(apps, &query).len();
                self.render_ms_store_ready(total, count, window, cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(title: &str, family: &str, publisher: Option<&str>, is_game: bool) -> MsStoreApp {
        MsStoreApp {
            aumid: format!("{family}!App"),
            family_name: family.into(),
            title: title.into(),
            publisher: publisher.map(str::to_string),
            version: Some("1.21.0.0".into()),
            install_dir: PathBuf::from(r"C:\Program Files\WindowsApps\Sample"),
            executable: Some("Game.exe".into()),
            store_id: None,
            icon_path: None,
            square_art: None,
            wide_art: None,
            is_game,
        }
    }

    #[test]
    fn filter_matches_title_publisher_family_and_aumid() {
        let apps = vec![
            sample(
                "Forza Horizon 5",
                "Microsoft.624F8B84B80_8wekyb3d8bbwe",
                Some("Xbox Game Studios"),
                true,
            ),
            sample(
                "Minecraft",
                "Microsoft.MinecraftUWP_8wekyb3d8bbwe",
                Some("Mojang"),
                false,
            ),
        ];
        assert_eq!(filter_apps(&apps, "").len(), 2);
        assert_eq!(filter_apps(&apps, "mojang").len(), 1);
        assert_eq!(filter_apps(&apps, "mojang")[0].title, "Minecraft");
        assert_eq!(filter_apps(&apps, "624f8b84b80").len(), 1);
        assert_eq!(
            filter_apps(&apps, "624f8b84b80")[0].title,
            "Forza Horizon 5"
        );
        assert!(filter_apps(&apps, "nonexistent").is_empty());
    }

    #[test]
    fn tooltip_combines_publisher_and_version() {
        let app = sample(
            "Minecraft",
            "Microsoft.MinecraftUWP_8wekyb3d8bbwe",
            Some("Mojang"),
            false,
        );
        assert_eq!(row_tooltip(&app).as_deref(), Some("Mojang · v1.21.0.0"));
    }

    #[test]
    fn selected_from_existing_recovers_family_and_aumid() {
        let existing = SideloadApp {
            title: "Minecraft".into(),
            platform: SideloadPlatform::Windows,
            ms_store_aumid: Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App".into()),
            install_folder: Some(PathBuf::from(r"C:\Games\MC")),
            executable: Some(PathBuf::from("Minecraft.Windows.exe")),
            ..Default::default()
        };
        let stub = selected_from_existing(&existing).expect("stub");
        assert_eq!(stub.aumid, "Microsoft.MinecraftUWP_8wekyb3d8bbwe!App");
        assert_eq!(stub.family_name, "Microsoft.MinecraftUWP_8wekyb3d8bbwe");
        assert_eq!(stub.executable.as_deref(), Some("Minecraft.Windows.exe"));
    }
}
