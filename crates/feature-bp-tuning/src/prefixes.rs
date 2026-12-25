//! 10-foot Wine/Proton Prefix Manager sheet (`Overlay::Prefixes`) for Big
//! Picture mode: browse managed and shared prefixes, view and launch games and
//! prefix tools, switch a prefix's Wine/Proton build, create a new standalone
//! prefix, and note desktop-only tools (`winecfg`, Winetricks GUI).

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Role, SharedString, Styled as _, Window,
    div,
};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_core::settings::WineInstallation;
use irori_services_prefixes::{
    CreatePrefixRequest, ManagedPrefixSummary, PrefixDetail, PrefixServiceExt as _,
};
use irori_ui::backend;
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::{t, t_args};
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::row_helpers::{bp_centered_overlay, bp_muted};
use irori_ui_bigpicture::tab_rail::bp_sheet_box;
use irori_ui_bigpicture::types::Overlay;

use crate::BpTuningView;

#[derive(Default)]
pub struct BpPrefixState {
    mode: PrefixSheetMode,
    ix: usize,
    loading: bool,
    busy: bool,
    prefixes: Vec<ManagedPrefixSummary>,
    detail: Option<PrefixDetail>,
    builds: Vec<WineInstallation>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
enum PrefixSheetMode {
    #[default]
    List,
    Detail(PathBuf),
    PickBuild(PathBuf),
    CreatePickBuild,
}

impl BpTuningView {
    pub(crate) fn open_prefixes_sheet(&mut self, cx: &mut Context<Self>) {
        self.prefixes.mode = PrefixSheetMode::List;
        self.prefixes.ix = 0;
        self.prefixes.detail = None;
        self.prefixes.loading = true;
        self.set_overlay(Some(Overlay::Prefixes), cx);
        self.reload_bp_prefixes(cx);
    }

    fn reload_bp_prefixes(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let app = b.settings.app();
        let task = irori_ui::state::run_infallible(cx, async move {
            let list = b.list_all_prefixes().await;
            let wines: Vec<WineInstallation> = irori_runtime::wine_installations_with_sources(&app)
                .await
                .into_iter()
                .map(|(w, _)| w)
                .collect();
            (list, wines)
        });
        cx.spawn(async move |this, cx| {
            let Some((list, wines)) = task.await else {
                return;
            };
            if let Err(e) = this.update(cx, |this, cx| {
                this.prefixes.loading = false;
                this.prefixes.prefixes = list;
                this.prefixes.builds = wines;
                this.host.notify(cx);
                cx.notify();
            }) {
                tracing::debug!("bp prefixes view closed before load: {e:#}");
            }
        })
        .detach();
    }

    fn open_bp_prefix_detail(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.prefixes.mode = PrefixSheetMode::Detail(path.clone());
        self.prefixes.ix = 0;
        self.prefixes.loading = true;
        self.prefixes.detail = None;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.prefix_detail(&path).await });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                this.prefixes.loading = false;
                if let Ok(detail) = res {
                    this.prefixes.detail = Some(detail);
                }
                this.host.notify(cx);
                cx.notify();
            }) {
                tracing::debug!("bp prefixes detail closed: {e:#}");
            }
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn prefixes_sheet_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.bp_prefix_row_count();
        match input {
            GamepadInput::Up if count > 0 => {
                self.prefixes.ix = if self.prefixes.ix == 0 {
                    count - 1
                } else {
                    self.prefixes.ix - 1
                };
                self.emit_cue(Cue::Move, cx);
            }
            GamepadInput::Down if count > 0 => {
                self.prefixes.ix = (self.prefixes.ix + 1) % count;
                self.emit_cue(Cue::Move, cx);
            }
            GamepadInput::Back | GamepadInput::Menu => {
                self.emit_cue(Cue::Back, cx);
                match self.prefixes.mode.clone() {
                    PrefixSheetMode::List => self.set_overlay(None, cx),
                    PrefixSheetMode::Detail(_) | PrefixSheetMode::CreatePickBuild => {
                        self.prefixes.mode = PrefixSheetMode::List;
                        self.prefixes.ix = 0;
                    }
                    PrefixSheetMode::PickBuild(path) => {
                        self.prefixes.mode = PrefixSheetMode::Detail(path);
                        self.prefixes.ix = 0;
                    }
                }
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                self.emit_cue(Cue::Confirm, cx);
                self.activate_bp_prefix_row(window, cx);
            }
            _ => {}
        }
        self.host.notify(cx);
        cx.notify();
    }

    fn bp_prefix_row_count(&self) -> usize {
        match &self.prefixes.mode {
            PrefixSheetMode::List => self.prefixes.prefixes.len() + 1,
            PrefixSheetMode::Detail(_) => self
                .prefixes
                .detail
                .as_ref()
                .map_or(0, |d| d.games.len() + d.tools.len() + 1),
            PrefixSheetMode::PickBuild(_) | PrefixSheetMode::CreatePickBuild => {
                self.prefixes.builds.len()
            }
        }
    }

    fn activate_bp_prefix_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prefixes.busy {
            return;
        }
        let ix = self.prefixes.ix;
        match self.prefixes.mode.clone() {
            PrefixSheetMode::List => {
                if ix == 0 {
                    self.prefixes.mode = PrefixSheetMode::CreatePickBuild;
                    self.prefixes.ix = 0;
                } else if let Some(entry) = self.prefixes.prefixes.get(ix - 1) {
                    self.open_bp_prefix_detail(entry.path.clone(), cx);
                }
            }
            PrefixSheetMode::Detail(path) => {
                let Some(detail) = self.prefixes.detail.clone() else {
                    return;
                };
                if ix == 0 {
                    self.prefixes.mode = PrefixSheetMode::PickBuild(path);
                    self.prefixes.ix = 0;
                    return;
                }
                let game_ix = ix - 1;
                let id = if let Some((gid, _)) = detail.games.get(game_ix) {
                    Some(gid.clone())
                } else {
                    detail
                        .tools
                        .get(game_ix.saturating_sub(detail.games.len()))
                        .map(|t| t.id.clone())
                };
                if let Some(id) = id {
                    self.launch_bp_prefix_entry(id, window, cx);
                }
            }
            PrefixSheetMode::PickBuild(path) => {
                let Some(build) = self.prefixes.builds.get(ix).cloned() else {
                    return;
                };
                self.apply_bp_prefix_build(path, build, window, cx);
            }
            PrefixSheetMode::CreatePickBuild => {
                let Some(build) = self.prefixes.builds.get(ix).cloned() else {
                    return;
                };
                self.create_bp_standalone_prefix(build, window, cx);
            }
        }
    }

    fn launch_bp_prefix_entry(&mut self, id: GameId, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.launch(&id, Default::default(), Vec::new()).await
        });
        self.set_overlay(None, cx);
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await
                && let Err(ue) = cx.update(|w, cx| {
                    w.push_notification(Notification::error(format!("{e:#}")), cx);
                })
            {
                tracing::debug!("bp prefix launch toast failed: {ue:#}");
            }
        })
        .detach();
    }

    fn apply_bp_prefix_build(
        &mut self,
        path: PathBuf,
        build: WineInstallation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(val) = serde_json::to_value(&build) else {
            return;
        };
        let b = backend(cx);
        let target = path.clone();
        self.prefixes.busy = true;
        let task = irori_ui::run(cx, async move {
            b.update_prefix_settings(&target, "wineVersion", Some(val))
                .await
                .map(|_| ())
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                this.prefixes.busy = false;
                match res {
                    Ok(()) => {
                        w.push_notification(
                            Notification::success(t("bigpicture.prefixes.build_updated")),
                            cx,
                        );
                        this.open_bp_prefix_detail(path, cx);
                    }
                    Err(err) => w.push_notification(Notification::error(format!("{err:#}")), cx),
                }
            }) {
                tracing::debug!("bp prefix build update view closed: {e:#}");
            }
        })
        .detach();
    }

    fn create_bp_standalone_prefix(
        &mut self,
        build: WineInstallation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n = self.prefixes.prefixes.len() + 1;
        let name = format!("Prefix {n}");
        let b = backend(cx);
        let app = b.settings.app();
        let path = irori_runtime::prefixes_root(&app).join(format!("prefix-{n}"));
        self.prefixes.busy = true;
        let req = CreatePrefixRequest {
            name: name.clone(),
            path: Some(path.clone()),
            wine: Some(build),
            arch: Some("win64".into()),
            profile_id: None,
            settings: Default::default(),
            on_step: None,
        };
        let task = irori_ui::run(cx, async move {
            b.create_standalone_prefix(req, CancellationToken::new())
                .await
                .map(|_| ())
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                this.prefixes.busy = false;
                match res {
                    Ok(()) => {
                        w.push_notification(
                            Notification::success(t_args(
                                "bigpicture.prefixes.created",
                                &[("name", &name)],
                            )),
                            cx,
                        );
                        this.reload_bp_prefixes(cx);
                        this.open_bp_prefix_detail(path, cx);
                    }
                    Err(err) => w.push_notification(Notification::error(format!("{err:#}")), cx),
                }
            }) {
                tracing::debug!("bp create prefix view closed: {e:#}");
            }
        })
        .detach();
    }

    pub(crate) fn render_prefixes_sheet(
        &mut self,
        c: Colors,
        _m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title: SharedString = match &self.prefixes.mode {
            PrefixSheetMode::List => t("bigpicture.prefixes.title"),
            PrefixSheetMode::Detail(_) => self
                .prefixes
                .detail
                .as_ref()
                .map(|d| SharedString::from(d.name.clone()))
                .unwrap_or_else(|| t("bigpicture.prefixes.title")),
            PrefixSheetMode::PickBuild(_) => t("bigpicture.prefixes.pick_build"),
            PrefixSheetMode::CreatePickBuild => t("bigpicture.prefixes.create_pick_build"),
        };
        let rows = self.render_bp_prefix_rows(c, cx);
        let desktop_note = matches!(self.prefixes.mode, PrefixSheetMode::Detail(_)).then(|| {
            h_flex()
                .gap_2()
                .items_center()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(c.muted.opacity(0.6))
                .child(
                    Icon::new(IconName::Info)
                        .small()
                        .text_color(c.muted_foreground),
                )
                .child(bp_muted(t("bigpicture.prefixes.desktop_only_note"), c))
        });
        let body = v_flex()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xl()
                            .font_bold()
                            .text_color(c.foreground)
                            .child(title.clone()),
                    )
                    .when(self.prefixes.loading || self.prefixes.busy, |r| {
                        r.child(Spinner::new())
                    }),
            )
            .child(v_flex().w_full().gap_2().children(rows))
            .children(desktop_note);
        bp_centered_overlay(
            "bp-prefixes-overlay",
            bp_sheet_box("bp-prefixes-sheet", Role::Dialog, title, 38.0, 44.0, c)
                .child(body)
                .into_any_element(),
        )
    }

    fn render_bp_prefix_rows(&self, c: Colors, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ix = self.prefixes.ix;
        let busy = self.prefixes.busy;
        match &self.prefixes.mode {
            PrefixSheetMode::List => {
                let mut rows = vec![Self::overlay_row(
                    "bp-pfx-create".into(),
                    IconName::Plus,
                    t("bigpicture.prefixes.new"),
                    (ix == 0, false, busy),
                    c,
                    |this, w, cx| {
                        this.prefixes.ix = 0;
                        this.activate_bp_prefix_row(w, cx);
                    },
                    cx,
                )];
                for (i, p) in self.prefixes.prefixes.iter().enumerate() {
                    let row_ix = i + 1;
                    let sub = format!("{} ({})", p.name, p.games.len() + p.tools.len());
                    rows.push(Self::overlay_row(
                        format!("bp-pfx-{i}").into(),
                        IconName::Wine,
                        sub.into(),
                        (ix == row_ix, false, false),
                        c,
                        move |this, w, cx| {
                            this.prefixes.ix = row_ix;
                            this.activate_bp_prefix_row(w, cx);
                        },
                        cx,
                    ));
                }
                rows
            }
            PrefixSheetMode::Detail(_) => {
                let Some(d) = &self.prefixes.detail else {
                    return Vec::new();
                };
                let mut rows = vec![Self::overlay_row(
                    "bp-pfx-switch-build".into(),
                    IconName::Wrench,
                    t("bigpicture.prefixes.switch_build"),
                    (ix == 0, false, busy),
                    c,
                    |this, w, cx| {
                        this.prefixes.ix = 0;
                        this.activate_bp_prefix_row(w, cx);
                    },
                    cx,
                )];
                for (i, (_, title)) in d.games.iter().enumerate() {
                    let row_ix = i + 1;
                    rows.push(Self::overlay_row(
                        format!("bp-pfx-game-{i}").into(),
                        IconName::Play,
                        title.clone().into(),
                        (ix == row_ix, false, false),
                        c,
                        move |this, w, cx| {
                            this.prefixes.ix = row_ix;
                            this.activate_bp_prefix_row(w, cx);
                        },
                        cx,
                    ));
                }
                for (i, tool) in d.tools.iter().enumerate() {
                    let row_ix = d.games.len() + i + 1;
                    rows.push(Self::overlay_row(
                        format!("bp-pfx-tool-{i}").into(),
                        IconName::Terminal,
                        tool.title.clone().into(),
                        (ix == row_ix, false, false),
                        c,
                        move |this, w, cx| {
                            this.prefixes.ix = row_ix;
                            this.activate_bp_prefix_row(w, cx);
                        },
                        cx,
                    ));
                }
                rows
            }
            PrefixSheetMode::PickBuild(_) | PrefixSheetMode::CreatePickBuild => self
                .prefixes
                .builds
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    Self::overlay_row(
                        format!("bp-pfx-build-{i}").into(),
                        IconName::Cpu,
                        b.name.clone().into(),
                        (ix == i, false, busy),
                        c,
                        move |this, w, cx| {
                            this.prefixes.ix = i;
                            this.activate_bp_prefix_row(w, cx);
                        },
                        cx,
                    )
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bp_prefix_state_defaults_and_mode_variants() {
        let mut st = BpPrefixState::default();
        assert!(matches!(st.mode, PrefixSheetMode::List));
        assert_eq!(st.ix, 0);
        assert!(st.prefixes.is_empty());
        let p = PathBuf::from("/tmp/prefixes/rpgs");
        st.mode = PrefixSheetMode::Detail(p.clone());
        assert_eq!(st.mode, PrefixSheetMode::Detail(p.clone()));
        st.mode = PrefixSheetMode::PickBuild(p.clone());
        assert_eq!(st.mode, PrefixSheetMode::PickBuild(p));
        st.mode = PrefixSheetMode::CreatePickBuild;
        assert_eq!(st.mode, PrefixSheetMode::CreatePickBuild);
    }
}
