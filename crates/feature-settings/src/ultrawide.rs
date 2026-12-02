//! 1-Click Ultrawide fixes panel under `Game Settings > Performance > Ultrawide`.
//!
//! Lazily detects the active display, matched live/catalog/engine fixes,
//! proxy DLL conflicts, Anti-Cheat status, and unified Steam Launch Options
//! only when the user opens this sub-tab.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, ElementId, Entity, EventEmitter,
    IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Window,
    div, px, rems,
};
use irori_core::GameId;
use irori_extras::wiki::pcgamingwiki::Support as PcgwSupport;
use irori_reshade::ultrawide::{
    FixSourceKind, FixStrategy, HexPreview, UltrawideConfig, UltrawideFixCandidate,
    UltrawideRecord, aspect_f32_le_hex,
};
use irori_services::{
    ModProgress, ModStoreCard, StoreInstallOutcome, StoreModProviderKind, UltrawideDisplayInfo,
    UltrawideStatus, format_compact_count,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

use crate::graphics_mods::GraphicsModsChanged;
use crate::hud::steam_guide::open_steam_launch_guide;
use crate::widgets::{RowState, field_row, group_panel};

const HEX_16_9_LE: &str = "39 8E E3 3F";

enum Load {
    Idle,
    Loading,
    Ready(Box<UltrawideStatus>),
    Failed(SharedString),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Installing,
    Toggling,
    Updating,
    Removing,
    HexPreviewing,
    HexApplying,
}

pub(crate) struct UltrawidePanel {
    id: GameId,
    load: Load,
    busy: Option<Busy>,
    config: UltrawideConfig,
    selected_candidate: usize,
    show_more_fixes: bool,
    show_hex: bool,
    hex_find_input: Entity<InputState>,
    hex_replace_input: Entity<InputState>,
    hex_preview: Option<Result<HexPreview, SharedString>>,
    installing_mod_id: Option<String>,
}

impl EventEmitter<GraphicsModsChanged> for UltrawidePanel {}

impl UltrawidePanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hex_find_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(HEX_16_9_LE);
            s.set_value(HEX_16_9_LE, window, cx);
            s
        });
        let hex_replace_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("8E E3 18 40");
            s.set_value(aspect_f32_le_hex(3440, 1440), window, cx);
            s
        });
        Self {
            id,
            load: Load::Idle,
            busy: None,
            config: UltrawideConfig::default(),
            selected_candidate: 0,
            show_more_fixes: false,
            show_hex: false,
            hex_find_input,
            hex_replace_input,
            hex_preview: None,
            installing_mod_id: None,
        }
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, Load::Idle | Load::Failed(_)) {
            self.reload(window, cx);
        }
    }

    pub(crate) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load = Load::Loading;
        cx.notify();
        let backend = backend(cx).clone();
        let id = self.id.clone();
        let task = run(cx, async move { backend.ultrawide_status(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(status) => {
                        this.hydrate_config(&status, window, cx);
                        this.selected_candidate = 0;
                        this.load = Load::Ready(Box::new(status));
                    }
                    Err(e) => {
                        this.load = Load::Failed(SharedString::from(format!("{e:#}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn hydrate_config(
        &mut self,
        status: &UltrawideStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(rec) = &status.installed {
            self.config = rec.config.clone();
        } else if let Some(disp) = &status.display {
            self.config.width = disp.width;
            self.config.height = disp.height;
        }
        let target_hex = aspect_f32_le_hex(self.config.width, self.config.height);
        self.hex_replace_input.update(cx, |s, cx| {
            s.set_value(target_hex, window, cx);
        });
    }

    fn set_resolution(
        &mut self,
        width: u32,
        height: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config.width = width;
        self.config.height = height;
        let hex = aspect_f32_le_hex(width, height);
        self.hex_replace_input.update(cx, |s, cx| {
            s.set_value(hex, window, cx);
        });
        cx.notify();
    }

    fn install_candidate(
        &mut self,
        candidate: UltrawideFixCandidate,
        local_archive: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Installing);
        cx.notify();
        let backend = backend(cx).clone();
        let id = self.id.clone();
        let cfg = self.config.clone();
        let task = run(cx, async move {
            backend
                .install_ultrawide_fix(&id, candidate, local_archive, cfg)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(rec) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.ultrawide.installed_notice",
                                &[("name", rec.name.as_str())],
                            )),
                            cx,
                        );
                        cx.emit(GraphicsModsChanged);
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn pick_local_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.ultrawide.pick_archive")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Local ultrawide fix")
                    .to_string();
                let candidate = UltrawideFixCandidate {
                    id: format!("local:{name}"),
                    name,
                    version: "local".into(),
                    source: FixSourceKind::LocalManual,
                    homepage: None,
                    notes: None,
                    strategy: FixStrategy::ArchiveMod {
                        url: String::new(),
                        sha256: None,
                        subdir: None,
                        proxy_dll: None,
                        renamable_proxy: true,
                        ini_patches: Vec::new(),
                    },
                    rank_score: 0,
                };
                this.install_candidate(candidate, Some(path), window, cx);
            });
        })
        .detach();
    }

    fn toggle_enabled(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Toggling);
        cx.notify();
        let backend = backend(cx).clone();
        let id = self.id.clone();
        let task = run(cx, async move {
            backend.set_ultrawide_enabled(&id, enabled).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(_) => {
                        cx.emit(GraphicsModsChanged);
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn apply_config_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Updating);
        cx.notify();
        let backend = backend(cx).clone();
        let id = self.id.clone();
        let cfg = self.config.clone();
        let task = run(
            cx,
            async move { backend.reconfigure_ultrawide(&id, cfg).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(_) => {
                        window.push_notification(
                            Notification::success(t("settings.ultrawide.updated_notice")),
                            cx,
                        );
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn remove_fix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Removing);
        cx.notify();
        let backend = backend(cx).clone();
        let id = self.id.clone();
        let task = run(cx, async move { backend.remove_ultrawide_fix(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(_) => {
                        window.push_notification(
                            Notification::success(t("settings.ultrawide.removed_notice")),
                            cx,
                        );
                        cx.emit(GraphicsModsChanged);
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn hex_inputs(&self, cx: &App) -> (String, String) {
        (
            self.hex_find_input.read(cx).value().trim().to_string(),
            self.hex_replace_input.read(cx).value().trim().to_string(),
        )
    }

    fn detected_exe(&self) -> Option<PathBuf> {
        match &self.load {
            Load::Ready(s) => s.detected_exe.clone(),
            _ => None,
        }
    }

    fn install_mod_fix(&mut self, card: ModStoreCard, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.installing_mod_id.is_some() {
            return;
        }
        self.installing_mod_id = Some(card.id.clone());
        cx.notify();
        let backend = backend(cx).clone();
        let id = self.id.clone();
        let card_clone = card.clone();
        let progress = ModProgress::default();
        let task = run(cx, async move {
            backend
                .install_store_mod_card(&id, &card_clone, progress)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing_mod_id = None;
                match res {
                    Ok(StoreInstallOutcome::Installed { names }) => {
                        let msg = if names.len() <= 1 {
                            t_args(
                                "settings.ultrawide.mod_fixes.installed_one",
                                &[(
                                    "name",
                                    names.first().map(String::as_str).unwrap_or(&card.name),
                                )],
                            )
                        } else {
                            t_args(
                                "settings.ultrawide.mod_fixes.installed_many",
                                &[
                                    ("name", card.name.as_str()),
                                    ("count", &(names.len() - 1).to_string()),
                                ],
                            )
                        };
                        window.push_notification(Notification::success(msg), cx);
                        cx.emit(GraphicsModsChanged);
                        this.reload(window, cx);
                    }
                    Ok(StoreInstallOutcome::WaitingForNxm { url, mod_name }) => {
                        cx.open_url(&url);
                        window.push_notification(
                            Notification::info(t_args(
                                "settings.ultrawide.mod_fixes.nexus_browser",
                                &[("name", mod_name.as_str())],
                            )),
                            cx,
                        );
                        cx.notify();
                    }
                    Ok(StoreInstallOutcome::NeedsFomod(_)) => {
                        window.push_notification(
                            Notification::info(t("settings.ultrawide.mod_fixes.needs_fomod")),
                            cx,
                        );
                        cx.notify();
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn remove_mod_fix(
        &mut self,
        mod_id: String,
        mod_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() || self.installing_mod_id.is_some() {
            return;
        }
        self.installing_mod_id = Some(mod_id.clone());
        cx.notify();
        let backend = backend(cx).clone();
        let id = self.id.clone();
        let task = run(cx, async move { backend.remove_mod(&id, &mod_id).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing_mod_id = None;
                match res {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.ultrawide.mod_fixes.removed",
                                &[("name", mod_name.as_str())],
                            )),
                            cx,
                        );
                        cx.emit(GraphicsModsChanged);
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn preview_hex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let (find, replace) = self.hex_inputs(cx);
        let (w, h) = (self.config.width, self.config.height);
        let target_exe = self.detected_exe();
        self.busy = Some(Busy::HexPreviewing);
        self.hex_preview = None;
        cx.notify();
        let backend = backend(cx).clone();
        let id = self.id.clone();
        let task = run(cx, async move {
            backend
                .preview_assisted_hex_ultrawide(&id, target_exe, find, replace, w, h)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.busy = None;
                this.hex_preview = Some(res.map_err(|e| SharedString::from(format!("{e:#}"))));
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_hex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let (find, replace) = self.hex_inputs(cx);
        let expected = match &self.hex_preview {
            Some(Ok(p)) if p.matches > 0 => Some(p.matches),
            _ => None,
        };
        let cfg = self.config.clone();
        let target_exe = self.detected_exe();
        self.busy = Some(Busy::HexApplying);
        cx.notify();
        let backend = backend(cx).clone();
        let id = self.id.clone();
        let task = run(cx, async move {
            backend
                .apply_assisted_hex_ultrawide(&id, target_exe, find, replace, expected, cfg)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(_) => {
                        window.push_notification(
                            Notification::success(t("settings.ultrawide.hex_applied_notice")),
                            cx,
                        );
                        cx.emit(GraphicsModsChanged);
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(Notification::error(format!("{e:#}")), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn render_aspect_preview(
        &self,
        display: Option<&UltrawideDisplayInfo>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let target_ratio = if self.config.height > 0 {
            self.config.width as f32 / self.config.height as f32
        } else {
            16.0 / 9.0
        };
        let target_label = aspect_label_from(self.config.width, self.config.height);
        let is_wide = target_ratio >= 2.0;
        let fill_pct = ((16.0 / 9.0) / target_ratio.max(1.0)).clamp(0.42, 1.0);
        let bar_w = rems(14.0);
        let inner_w = rems(14.0 * fill_pct);

        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2()
            .rounded(theme.radius)
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child(format!(
                                "{}×{} ({target_label})",
                                self.config.width, self.config.height
                            )),
                    )
                    .when_some(display, |this, d| {
                        this.child(div().text_xs().text_color(theme.muted_foreground).child(
                            t_args(
                                "settings.ultrawide.detected_display",
                                &[
                                    ("res", &format!("{}×{}", d.width, d.height)),
                                    ("aspect", d.aspect_label.as_str()),
                                ],
                            ),
                        ))
                    }),
            )
            .child(
                div()
                    .relative()
                    .w(bar_w)
                    .h(rems(2.2))
                    .rounded(px(4.))
                    .bg(if is_wide {
                        theme.primary.opacity(0.18)
                    } else {
                        theme.muted
                    })
                    .border_1()
                    .border_color(if is_wide { theme.primary } else { theme.border })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(inner_w)
                            .h_full()
                            .border_x_1()
                            .border_color(theme.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("16:9"),
                    ),
            )
            .into_any_element()
    }

    fn render_installed_controls(
        &self,
        rec: &UltrawideRecord,
        status: &UltrawideStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let config_dirty = rec.config != self.config;
        let fov_pct = format!("{}%", (self.config.fov_scale * 100.0).round() as i32);
        let status_tag = if rec.enabled {
            Tag::success()
                .xsmall()
                .child(t("settings.ultrawide.state.active"))
        } else {
            Tag::secondary()
                .xsmall()
                .child(t("settings.ultrawide.state.paused"))
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        let tracked_files = rec.created_files.len() + rec.backups.len();
        rows.push(
            field_row(
                RowState {
                    label: SharedString::from(rec.name.clone()),
                    help: t_args(
                        "settings.ultrawide.installed_summary",
                        &[
                            ("source", rec.source.label()),
                            ("files", &tracked_files.to_string()),
                        ],
                    ),
                    status: Some(status_tag.into_any_element()),
                    ..Default::default()
                },
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Switch::new("uw-enabled")
                            .checked(rec.enabled)
                            .disabled(busy)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                this.toggle_enabled(*checked, window, cx);
                            })),
                    )
                    .child(
                        Button::new("uw-remove")
                            .danger()
                            .small()
                            .outline()
                            .icon(IconName::Trash)
                            .label(t("settings.ultrawide.revert_remove"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.remove_fix(window, cx);
                            })),
                    )
                    .into_any_element(),
                cx,
            )
            .into_any_element(),
        );

        rows.push(
            field_row(
                RowState {
                    label: t("settings.ultrawide.follow_display.label"),
                    help: t("settings.ultrawide.follow_display.help"),
                    ..Default::default()
                },
                Switch::new("uw-follow-display")
                    .checked(self.config.follow_display)
                    .disabled(busy)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.config.follow_display = *checked;
                        cx.notify();
                    }))
                    .into_any_element(),
                cx,
            )
            .into_any_element(),
        );

        rows.push(
            field_row(
                RowState {
                    label: t("settings.ultrawide.pause_on_standard.label"),
                    help: t("settings.ultrawide.pause_on_standard.help"),
                    ..Default::default()
                },
                Switch::new("uw-pause-standard")
                    .checked(self.config.pause_on_16_9)
                    .disabled(busy)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.config.pause_on_16_9 = *checked;
                        cx.notify();
                    }))
                    .into_any_element(),
                cx,
            )
            .into_any_element(),
        );

        rows.push(
            field_row(
                RowState {
                    label: t("settings.ultrawide.center_hud.label"),
                    help: t("settings.ultrawide.center_hud.help"),
                    ..Default::default()
                },
                Switch::new("uw-center-hud")
                    .checked(self.config.center_hud)
                    .disabled(busy)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.config.center_hud = *checked;
                        cx.notify();
                    }))
                    .into_any_element(),
                cx,
            )
            .into_any_element(),
        );

        rows.push(
            field_row(
                RowState {
                    label: t("settings.ultrawide.fov_scale.label"),
                    help: t("settings.ultrawide.fov_scale.help"),
                    ..Default::default()
                },
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        Button::new("uw-fov-dec")
                            .outline()
                            .xsmall()
                            .label("-")
                            .disabled(busy || self.config.fov_scale <= 0.75)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.config.fov_scale =
                                    ((this.config.fov_scale - 0.05).max(0.75) * 100.0).round()
                                        / 100.0;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .min_w(rems(3.2))
                            .text_center()
                            .text_xs()
                            .font_medium()
                            .child(fov_pct),
                    )
                    .child(
                        Button::new("uw-fov-inc")
                            .outline()
                            .xsmall()
                            .label("+")
                            .disabled(busy || self.config.fov_scale >= 1.5)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.config.fov_scale =
                                    ((this.config.fov_scale + 0.05).min(1.5) * 100.0).round()
                                        / 100.0;
                                cx.notify();
                            })),
                    )
                    .when(config_dirty, |this| {
                        this.child(
                            Button::new("uw-apply-cfg")
                                .primary()
                                .small()
                                .label(t("settings.ultrawide.apply_changes"))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.apply_config_changes(window, cx);
                                })),
                        )
                    })
                    .into_any_element(),
                cx,
            )
            .into_any_element(),
        );

        if let Some(snippet) = &status.steam_launch_options {
            let snippet_str = SharedString::from(snippet.clone());
            let snippet_copy = snippet_str.clone();
            let snippet_guide = snippet_str.clone();
            let game_title = backend(cx)
                .game(&self.id)
                .map(|g| SharedString::from(g.title.clone()));
            rows.push(
                field_row(
                    RowState {
                        label: t("settings.ultrawide.steam_launch.label"),
                        help: t("settings.ultrawide.steam_launch.help"),
                        stacked: true,
                        ..Default::default()
                    },
                    v_flex()
                        .w_full()
                        .gap_2()
                        .child(
                            div()
                                .w_full()
                                .p_2()
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().secondary)
                                .border_1()
                                .border_color(cx.theme().border)
                                .text_xs()
                                .font_family(cx.theme().mono_font_family.clone())
                                .child(snippet_str),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("uw-steam-copy")
                                        .primary()
                                        .small()
                                        .icon(IconName::Copy)
                                        .label(t("settings.hud.steam.copy"))
                                        .on_click(move |_, window, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                snippet_copy.to_string(),
                                            ));
                                            window.push_notification(
                                                Notification::success(t(
                                                    "settings.hud.steam.copied",
                                                )),
                                                cx,
                                            );
                                        }),
                                )
                                .child(
                                    Button::new("uw-steam-guide")
                                        .ghost()
                                        .small()
                                        .icon(IconName::CircleQuestionMark)
                                        .label(t("settings.hud.steam.how_to_paste"))
                                        .on_click(move |_, window, cx| {
                                            open_steam_launch_guide(
                                                snippet_guide.clone(),
                                                game_title.clone(),
                                                t("settings.hud.steam.copy"),
                                                t("settings.hud.steam.copied"),
                                                window,
                                                cx,
                                            );
                                        }),
                                ),
                        )
                        .into_any_element(),
                    cx,
                )
                .into_any_element(),
            );
        }

        group_panel(cx).children(rows).into_any_element()
    }

    fn render_hex_section(&self, status: &UltrawideStatus, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some();
        let blocked = status.has_anticheat;
        let target_label = status
            .detected_exe
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("game.exe")
            .to_string();

        let toggle_btn = Button::new("uw-toggle-hex")
            .ghost()
            .small()
            .icon(if self.show_hex {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .label(t("settings.ultrawide.hex.title"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_hex = !this.show_hex;
                cx.notify();
            }));

        if !self.show_hex {
            return div().child(toggle_btn).into_any_element();
        }

        let mut rows: Vec<AnyElement> = Vec::new();
        if blocked {
            rows.push(
                div()
                    .p_3()
                    .child(Alert::warning(
                        "uw-hex-anticheat",
                        t("settings.ultrawide.hex.anticheat_blocked"),
                    ))
                    .into_any_element(),
            );
        } else {
            rows.push(
                field_row(
                    RowState {
                        label: t("settings.ultrawide.hex.find_label"),
                        help: t_args(
                            "settings.ultrawide.hex.target_help",
                            &[("exe", target_label.as_str())],
                        ),
                        ..Default::default()
                    },
                    div()
                        .w(rems(13.0))
                        .child(Input::new(&self.hex_find_input).small())
                        .into_any_element(),
                    cx,
                )
                .into_any_element(),
            );
            rows.push(
                field_row(
                    RowState {
                        label: t("settings.ultrawide.hex.replace_label"),
                        help: t("settings.ultrawide.hex.replace_help"),
                        ..Default::default()
                    },
                    div()
                        .w(rems(13.0))
                        .child(Input::new(&self.hex_replace_input).small())
                        .into_any_element(),
                    cx,
                )
                .into_any_element(),
            );

            let preview_el = match &self.hex_preview {
                Some(Ok(prev)) => {
                    let msg = if prev.matches == 0 {
                        t("settings.ultrawide.hex.no_matches")
                    } else {
                        t_args(
                            "settings.ultrawide.hex.matches_found",
                            &[("count", &prev.matches.to_string())],
                        )
                    };
                    Some(
                        div()
                            .text_xs()
                            .text_color(if prev.matches > 0 {
                                cx.theme().success
                            } else {
                                cx.theme().warning
                            })
                            .child(msg)
                            .into_any_element(),
                    )
                }
                Some(Err(err)) => Some(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(err.clone())
                        .into_any_element(),
                ),
                None => None,
            };

            let can_apply = matches!(&self.hex_preview, Some(Ok(p)) if p.matches > 0);
            rows.push(
                field_row(
                    RowState {
                        label: t("settings.ultrawide.hex.actions_label"),
                        help: t("settings.ultrawide.hex.actions_help"),
                        ..Default::default()
                    },
                    h_flex()
                        .gap_2()
                        .items_center()
                        .children(preview_el)
                        .child(
                            Button::new("uw-hex-preview")
                                .outline()
                                .small()
                                .label(t("settings.ultrawide.hex.preview"))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.preview_hex(window, cx);
                                })),
                        )
                        .child(
                            Button::new("uw-hex-apply")
                                .primary()
                                .small()
                                .label(t("settings.ultrawide.hex.apply"))
                                .disabled(busy || !can_apply)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.apply_hex(window, cx);
                                })),
                        )
                        .into_any_element(),
                    cx,
                )
                .into_any_element(),
            );
        }

        v_flex()
            .w_full()
            .gap_2()
            .child(toggle_btn)
            .child(group_panel(cx).children(rows))
            .into_any_element()
    }
}

impl Render for UltrawidePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let busy = self.busy.is_some();

        match &self.load {
            Load::Idle | Load::Loading => group_panel(cx)
                .child(
                    h_flex()
                        .p_4()
                        .gap_2()
                        .items_center()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::Loader).small())
                        .child(t("settings.ultrawide.loading")),
                )
                .into_any_element(),
            Load::Failed(msg) => {
                let err = msg.clone();
                group_panel(cx)
                    .child(field_row(
                        RowState {
                            label: t("settings.ultrawide.load_failed"),
                            help: err,
                            ..Default::default()
                        },
                        Button::new("uw-retry")
                            .outline()
                            .small()
                            .label(t("settings.common.try_again"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload(window, cx);
                            }))
                            .into_any_element(),
                        cx,
                    ))
                    .into_any_element()
            }
            Load::Ready(status) => {
                let status = status.clone();
                let mut root = v_flex().w_full().gap_3();

                if let Some(PcgwSupport::Full) = status.pcgw_support {
                    root = root.child(Alert::info(
                        "uw-pcgw-native",
                        t("settings.ultrawide.pcgw_native"),
                    ));
                }

                if let Some(conflict) = &status.proxy_conflict
                    && !conflict.auto_resolved
                {
                    let owner = conflict
                        .occupied_by
                        .as_deref()
                        .unwrap_or("another graphics mod");
                    root = root.child(Alert::warning(
                        "uw-proxy-conflict",
                        t_args(
                            "settings.ultrawide.proxy_conflict",
                            &[("dll", conflict.requested.as_str()), ("owner", owner)],
                        ),
                    ));
                }

                for (ix, warn) in status.warnings.iter().enumerate() {
                    root = root.child(Alert::warning(
                        ElementId::Name(format!("uw-warn-{ix}").into()),
                        SharedString::from(warn.clone()),
                    ));
                }

                root = root.child(self.render_aspect_preview(status.display.as_ref(), cx));

                // Target resolution presets
                let mut preset_row = h_flex().gap_1p5().flex_wrap();
                if let Some(disp) = &status.display {
                    let (dw, dh) = (disp.width, disp.height);
                    let active = self.config.width == dw && self.config.height == dh;
                    preset_row = preset_row.child(
                        Button::new("uw-preset-current")
                            .xsmall()
                            .when(active, |b| b.primary())
                            .when(!active, |b| b.outline())
                            .label(t_args(
                                "settings.ultrawide.preset_current",
                                &[("res", &format!("{dw}×{dh}"))],
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_resolution(dw, dh, window, cx);
                            })),
                    );
                }
                for (id_s, label, w, h) in [
                    ("uw-preset-21-9", "21:9 (3440×1440)", 3440u32, 1440u32),
                    ("uw-preset-32-9", "32:9 (5120×1440)", 5120u32, 1440u32),
                    ("uw-preset-16-10", "16:10 (1920×1200)", 1920u32, 1200u32),
                ] {
                    let active = self.config.width == w && self.config.height == h;
                    preset_row = preset_row.child(
                        Button::new(id_s)
                            .xsmall()
                            .when(active, |b| b.primary())
                            .when(!active, |b| b.outline())
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_resolution(w, h, window, cx);
                            })),
                    );
                }

                let mut setup_rows: Vec<AnyElement> = vec![
                    field_row(
                        RowState {
                            label: t("settings.ultrawide.resolution.label"),
                            help: t("settings.ultrawide.resolution.help"),
                            stacked: true,
                            ..Default::default()
                        },
                        preset_row.into_any_element(),
                        cx,
                    )
                    .into_any_element(),
                ];

                if status.installed.is_none() {
                    if let Some(best) = status
                        .candidates
                        .get(self.selected_candidate)
                        .or_else(|| status.candidates.first())
                        .cloned()
                    {
                        let blocked_hex = status.has_anticheat
                            && matches!(best.strategy, FixStrategy::HexPatch(_));
                        let help = best.notes.clone().unwrap_or_else(|| {
                            t_args(
                                "settings.ultrawide.candidate_source",
                                &[("source", best.source.label())],
                            )
                            .to_string()
                        });
                        let candidate_for_click = best.clone();
                        setup_rows.push(
                            field_row(
                                RowState {
                                    label: SharedString::from(best.name.clone()),
                                    help: SharedString::from(help),
                                    tag: Some(SharedString::from(best.source.label())),
                                    ..Default::default()
                                },
                                Button::new("uw-install-best")
                                    .primary()
                                    .small()
                                    .icon(IconName::Sparkles)
                                    .label(t("settings.ultrawide.apply_fix"))
                                    .disabled(busy || blocked_hex)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.install_candidate(
                                            candidate_for_click.clone(),
                                            None,
                                            window,
                                            cx,
                                        );
                                    }))
                                    .into_any_element(),
                                cx,
                            )
                            .into_any_element(),
                        );
                    } else if status.mod_fixes.is_empty() {
                        let empty_help = if status.nexus_connected {
                            t("settings.ultrawide.no_match.help")
                        } else {
                            t("settings.ultrawide.no_match.help_nexus")
                        };
                        let mut actions = h_flex().gap_2().items_center();
                        if let Some(pcgw_url) = status.pcgw_url.clone() {
                            actions = actions.child(
                                Button::new("uw-pcgw-empty")
                                    .outline()
                                    .small()
                                    .icon(IconName::ExternalLink)
                                    .label(t("settings.ultrawide.open_pcgw"))
                                    .on_click(move |_, _, cx| {
                                        cx.open_url(&pcgw_url);
                                    }),
                            );
                        }
                        actions = actions.child(
                            Button::new("uw-pick-local-empty")
                                .outline()
                                .small()
                                .icon(IconName::FolderOpen)
                                .label(t("settings.ultrawide.install_local"))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_local_archive(window, cx);
                                })),
                        );
                        setup_rows.push(
                            field_row(
                                RowState {
                                    label: t("settings.ultrawide.no_match.label"),
                                    help: empty_help,
                                    ..Default::default()
                                },
                                actions.into_any_element(),
                                cx,
                            )
                            .into_any_element(),
                        );
                    }
                }

                root = root.child(group_panel(cx).children(setup_rows));

                if let Some(rec) = &status.installed {
                    root = root.child(self.render_installed_controls(rec, &status, cx));
                }

                if !status.mod_fixes.is_empty() {
                    let mod_busy = busy || self.installing_mod_id.is_some();
                    let promote_first = status.installed.is_none() && status.candidates.is_empty();
                    let mod_rows: Vec<AnyElement> = status
                        .mod_fixes
                        .iter()
                        .enumerate()
                        .map(|(ix, card)| {
                            let provider_label = match card.provider {
                                StoreModProviderKind::Thunderstore => "Thunderstore",
                                StoreModProviderKind::GameBanana => "GameBanana",
                                StoreModProviderKind::Nexus => "Nexus Mods",
                                StoreModProviderKind::All => "Mod Store",
                            };
                            let dl_str = t_args(
                                "settings.ultrawide.mod_fixes.downloads",
                                &[("count", &format_compact_count(card.downloads))],
                            );
                            let summary = card.summary.trim();
                            let help_text = if summary.is_empty() {
                                format!("{dl_str} · {}", card.author)
                            } else {
                                let short: String = summary.chars().take(120).collect();
                                let ellipsis = if summary.chars().count() > 120 {
                                    "…"
                                } else {
                                    ""
                                };
                                format!("{dl_str} · {} · {short}{ellipsis}", card.author)
                            };
                            let mut right = h_flex().gap_1p5().items_center();
                            if let Some(url) = card.page_url.clone() {
                                right = right.child(
                                    Button::new(ElementId::Name(
                                        format!("uw-mod-open-{ix}").into(),
                                    ))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::ExternalLink)
                                    .on_click(
                                        move |_, _, cx| {
                                            cx.open_url(&url);
                                        },
                                    ),
                                );
                            }
                            let is_this_busy = self.installing_mod_id.as_deref()
                                == Some(card.id.as_str())
                                || card.installed_mod_id.as_deref().is_some_and(|mid| {
                                    self.installing_mod_id.as_deref() == Some(mid)
                                });
                            let status_tag = if card.installed_mod_id.is_some() {
                                Some(
                                    Tag::success()
                                        .xsmall()
                                        .child(t("settings.ultrawide.mod_fixes.installed_tag"))
                                        .into_any_element(),
                                )
                            } else {
                                None
                            };
                            if let Some(mod_id) = card.installed_mod_id.clone() {
                                let mod_name = card.name.clone();
                                right = right.child(
                                    Button::new(ElementId::Name(format!("uw-mod-rm-{ix}").into()))
                                        .danger()
                                        .outline()
                                        .xsmall()
                                        .icon(IconName::Trash)
                                        .label(t("settings.ultrawide.mod_fixes.remove"))
                                        .disabled(mod_busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.remove_mod_fix(
                                                mod_id.clone(),
                                                mod_name.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                );
                            } else {
                                let card_click = card.clone();
                                let btn = Button::new(ElementId::Name(
                                    format!("uw-mod-inst-{ix}").into(),
                                ))
                                .small()
                                .icon(IconName::Download)
                                .label(if is_this_busy {
                                    t("settings.ultrawide.mod_fixes.installing")
                                } else {
                                    t("settings.ultrawide.mod_fixes.install")
                                })
                                .disabled(mod_busy)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.install_mod_fix(card_click.clone(), window, cx);
                                    },
                                ));
                                right = right.child(if promote_first && ix == 0 {
                                    btn.primary()
                                } else {
                                    btn.outline()
                                });
                            }
                            field_row(
                                RowState {
                                    label: SharedString::from(card.name.clone()),
                                    help: SharedString::from(help_text),
                                    tag: Some(SharedString::from(provider_label)),
                                    status: status_tag,
                                    ..Default::default()
                                },
                                right.into_any_element(),
                                cx,
                            )
                            .into_any_element()
                        })
                        .collect();

                    root = root.child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(t("settings.ultrawide.mod_fixes.heading")),
                            )
                            .child(group_panel(cx).children(mod_rows)),
                    );
                }

                // Collapsible "Other fixes & local archive"
                let more_btn = Button::new("uw-toggle-more")
                    .ghost()
                    .small()
                    .icon(if self.show_more_fixes {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .label(t("settings.ultrawide.more_fixes"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_more_fixes = !this.show_more_fixes;
                        cx.notify();
                    }));

                if self.show_more_fixes {
                    let mut more_rows: Vec<AnyElement> = status
                        .candidates
                        .iter()
                        .enumerate()
                        .map(|(ix, cand)| {
                            let c_clone = cand.clone();
                            field_row(
                                RowState {
                                    label: SharedString::from(cand.name.clone()),
                                    help: SharedString::from(
                                        cand.notes.clone().unwrap_or_default(),
                                    ),
                                    tag: Some(SharedString::from(cand.source.label())),
                                    ..Default::default()
                                },
                                Button::new(ElementId::Name(format!("uw-cand-{ix}").into()))
                                    .outline()
                                    .xsmall()
                                    .label(t("settings.ultrawide.apply_fix"))
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.install_candidate(c_clone.clone(), None, window, cx);
                                    }))
                                    .into_any_element(),
                                cx,
                            )
                            .into_any_element()
                        })
                        .collect();
                    let mut local_actions = h_flex().gap_2().items_center();
                    if let Some(pcgw_url) = status.pcgw_url.clone() {
                        local_actions = local_actions.child(
                            Button::new("uw-pcgw-more")
                                .outline()
                                .small()
                                .icon(IconName::ExternalLink)
                                .label(t("settings.ultrawide.open_pcgw"))
                                .on_click(move |_, _, cx| {
                                    cx.open_url(&pcgw_url);
                                }),
                        );
                    }
                    local_actions = local_actions.child(
                        Button::new("uw-pick-local")
                            .outline()
                            .small()
                            .icon(IconName::FolderOpen)
                            .label(t("settings.ultrawide.install_local"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_local_archive(window, cx);
                            })),
                    );
                    more_rows.push(
                        field_row(
                            RowState {
                                label: t("settings.ultrawide.local_archive.label"),
                                help: t("settings.ultrawide.local_archive.help"),
                                ..Default::default()
                            },
                            local_actions.into_any_element(),
                            cx,
                        )
                        .into_any_element(),
                    );
                    root = root.child(
                        v_flex()
                            .w_full()
                            .gap_2()
                            .child(more_btn)
                            .child(group_panel(cx).children(more_rows)),
                    );
                } else {
                    root = root.child(more_btn);
                }

                // Collapsible Assisted Hex Patch
                root = root.child(self.render_hex_section(&status, cx));

                root.into_any_element()
            }
        }
    }
}

fn aspect_label_from(width: u32, height: u32) -> &'static str {
    if height == 0 {
        return "16:9";
    }
    let ratio = f32::from(width as u16) / f32::from(height as u16);
    if ratio >= 3.2 {
        "32:9"
    } else if ratio >= 2.2 {
        "21:9"
    } else if ratio >= 2.0 {
        "18:9"
    } else if (1.55..=1.65).contains(&ratio) {
        "16:10"
    } else {
        "16:9"
    }
}
