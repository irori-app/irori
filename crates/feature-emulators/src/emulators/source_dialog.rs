//! Obtainium-style "Add emulator" modal with 3 capsule tabs:
//! - `Repository`: paste a GitHub / GitLab / Forgejo URL, auto-detect host
//!   release assets & checksums, pick systems and preserved paths.
//! - `Portable`: adopt an existing external portable emulator folder for safe
//!   in-place updates with live detection of preserved BIOS/save/config paths.
//! - `Local`: register a local binary (reusing [`CustomEngineDialog`]).

#[cfg(test)]
mod local_tests;
mod portable;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div,
};
use irori_engines::custom::CustomEngine;
use irori_engines::forges::probe::{self, ProbeResult};
use irori_engines::portable::detect::DetectedPortable;
use irori_engines::{Host, ReleaseChannel, systems};
use irori_ui::backend;
use irori_ui::components::{CapsuleTab, CapsuleTabs, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::custom::{CustomEngineDialog, capsule_text_input};
use super::ops::{InstallTarget, start_install};
use super::ui::{
    TitledDialog, channel_label, dialog_scroll_height, open_titled_dialog, scrollable_viewport,
    semantic_pill,
};
use super::validation::FieldError;
use crate::common::{
    PILL, muted_xs, notify_error, notify_success, segmented_pill, segmented_track,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceTab {
    Repository,
    Portable,
    Local,
}

#[derive(Debug, Clone, PartialEq)]
struct EngineChoice {
    id: SharedString,
    name: SharedString,
}

impl SelectItem for EngineChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.name.clone()
    }
    fn value(&self) -> &SharedString {
        &self.id
    }
}

/// Open the unified 3-tab "Add emulator" modal (`Repository | Portable | Local`).
pub(super) fn open_add_source_dialog(
    initial_tab: SourceTab,
    initial_engine: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let dialog = cx.new(|cx| AddSourceDialog::new(initial_tab, initial_engine, window, cx));
    open_titled_dialog(
        TitledDialog {
            width_rem: 38.,
            icon: IconName::Plus,
            tone: PillTone::Primary,
            title: t("manage.emulators.source.title"),
            tip: None,
        },
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

struct AddSourceDialog {
    tab: SourceTab,
    // Repository tab
    repo_url: Entity<InputState>,
    repo_name: Entity<InputState>,
    asset_regex: Entity<InputState>,
    preserve_input: Entity<InputState>,
    repo_channel: ReleaseChannel,
    repo_track_only: bool,
    repo_systems: BTreeSet<String>,
    probing: bool,
    probe_result: Option<ProbeResult>,
    selected_asset: Option<String>,
    saving: bool,
    // Portable tab
    portable_engine: Entity<SelectState<Vec<EngineChoice>>>,
    portable_choices: Vec<EngineChoice>,
    portable_dir: Entity<InputState>,
    portable_program: Entity<InputState>,
    portable_version: Entity<InputState>,
    portable_preserve: Entity<InputState>,
    portable_error: Option<FieldError>,
    detected_protected: Vec<String>,
    detected_multi: Vec<DetectedPortable>,
    save_emulators_root: bool,
    // Local tab
    local_form: Entity<CustomEngineDialog>,
    _subscriptions: Vec<Subscription>,
}

impl AddSourceDialog {
    fn new(
        initial_tab: SourceTab,
        initial_engine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let repo_url = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.emulators.source.url_placeholder"))
        });
        let repo_name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.emulators.custom.name_placeholder"))
        });
        let asset_regex = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.emulators.source.asset_regex_placeholder"))
        });
        let preserve_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.emulators.source.preserve_placeholder"))
        });

        let mut engine_choices: Vec<EngineChoice> = irori_engines::engines()
            .iter()
            .map(|m| EngineChoice {
                id: m.id.clone().into(),
                name: m.name.clone().into(),
            })
            .collect();
        engine_choices.sort_by_key(|c| c.name.to_lowercase());
        let selected_ix = initial_engine
            .as_deref()
            .and_then(|id| engine_choices.iter().position(|c| c.id.as_ref() == id))
            .unwrap_or(0);
        let portable_choices = engine_choices.clone();
        let portable_engine = cx.new(|cx| {
            SelectState::new(
                engine_choices,
                (!irori_engines::engines().is_empty())
                    .then_some(IndexPath::default().row(selected_ix)),
                window,
                cx,
            )
        });
        let saved_root = backend(cx).settings.app().emulators_folder.clone();
        let portable_dir = cx.new(|cx| {
            let s = InputState::new(window, cx)
                .placeholder(t("manage.emulators.source.portable.folder_placeholder"));
            if initial_engine.is_none() && !saved_root.trim().is_empty() {
                s.default_value(saved_root)
            } else {
                s
            }
        });
        let portable_program = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.emulators.custom.program_placeholder"))
        });
        let portable_version = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.emulators.source.portable.version_placeholder"))
        });
        let portable_preserve = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.emulators.source.preserve_placeholder"))
        });
        let local_form = cx.new(|cx| CustomEngineDialog::new(None, None, window, cx));

        let repaint_input = |cx: &mut Context<Self>, input: &Entity<InputState>| {
            cx.subscribe(input, |this, source, ev, cx| {
                if matches!(ev, InputEvent::Change) {
                    if source == this.portable_program
                        || source == this.portable_dir
                        || source == this.portable_preserve
                    {
                        this.portable_error = None;
                    }
                    cx.notify();
                }
            })
        };
        let subscriptions = vec![
            repaint_input(cx, &repo_url),
            repaint_input(cx, &repo_name),
            repaint_input(cx, &asset_regex),
            repaint_input(cx, &portable_dir),
            repaint_input(cx, &portable_program),
            repaint_input(cx, &portable_preserve),
            cx.subscribe_in(
                &portable_engine,
                window,
                |this, _, ev: &SelectEvent<Vec<EngineChoice>>, window, cx| {
                    if matches!(ev, SelectEvent::Confirm(_)) {
                        this.scan_portable_dir(window, cx);
                    }
                },
            ),
        ];

        Self {
            tab: initial_tab,
            repo_url,
            repo_name,
            asset_regex,
            preserve_input,
            repo_channel: ReleaseChannel::Stable,
            repo_track_only: false,
            repo_systems: BTreeSet::new(),
            probing: false,
            probe_result: None,
            selected_asset: None,
            saving: false,
            portable_engine,
            portable_choices,
            portable_dir,
            portable_program,
            portable_version,
            portable_preserve,
            portable_error: None,
            detected_protected: Vec::new(),
            detected_multi: Vec::new(),
            save_emulators_root: true,
            local_form,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn parse_preserve_list(raw: &str) -> Vec<String> {
        raw.split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    }

    fn detect_repo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.probing {
            return;
        }
        let url = self.repo_url.read(cx).value().trim().to_string();
        if url.is_empty() {
            return;
        }
        self.probing = true;
        cx.notify();
        let (b, ch) = (backend(cx), self.repo_channel);
        let task = irori_ui::run(cx, async move { b.probe_emulator_repo(&url, ch).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.probing = false;
                match res {
                    Ok(probe) => {
                        if this.repo_name.read(cx).value().trim().is_empty() {
                            let suggested = probe.repo.suggested_name.clone();
                            this.repo_name
                                .update(cx, |s, cx| s.set_value(suggested, window, cx));
                        }
                        if let Some(pat) = probe.suggested_pattern.clone() {
                            this.asset_regex
                                .update(cx, |s, cx| s.set_value(pat, window, cx));
                        }
                        this.selected_asset = probe.assets.first().map(|a| a.name.clone());
                        this.probe_result = Some(probe);
                    }
                    Err(e) => {
                        notify_error(t("manage.emulators.source.detect_failed"), &e, window, cx);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("source dialog closed before repo probe finished: {err:#}");
            }
        })
        .detach();
    }

    fn save_repo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let url = self.repo_url.read(cx).value().trim().to_string();
        let parsed = match self.probe_result.as_ref() {
            Some(p) => p.repo.clone(),
            None => match probe::parse_repo_url(&url) {
                Ok(p) => p,
                Err(e) => {
                    notify_error(t("manage.emulators.custom.save_failed"), &e, window, cx);
                    return;
                }
            },
        };
        let pattern = self.asset_regex.read(cx).value().trim().to_string();
        let name = {
            let typed = self.repo_name.read(cx).value().trim().to_string();
            if typed.is_empty() {
                parsed.suggested_name.clone()
            } else {
                typed
            }
        };
        let checksums = self
            .probe_result
            .as_ref()
            .and_then(|p| p.suggested_checksums.clone());
        let source = probe::build_source(
            &parsed,
            Host::current(),
            pattern,
            self.repo_channel,
            checksums,
        );
        let def = CustomEngine {
            name: name.clone(),
            program: PathBuf::new(),
            args: "{rom}".into(),
            systems: self.repo_systems.iter().cloned().collect(),
            source: Some(source),
            homepage: parsed.homepage,
            preserve_paths: Self::parse_preserve_list(
                self.preserve_input.read(cx).value().as_ref(),
            ),
            track_only: self.repo_track_only,
            ..Default::default()
        };
        let track_only = self.repo_track_only;
        self.saving = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.save_custom_engine(None, def).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match res {
                    Ok(saved_id) => {
                        window.close_dialog(cx);
                        if !track_only {
                            start_install(
                                InstallTarget::Engine {
                                    id: saved_id,
                                    release: None,
                                    make_default: true,
                                },
                                cx,
                            );
                        } else {
                            notify_success(
                                t_args("manage.emulators.custom.saved", &[("engine", &name)]),
                                window,
                                cx,
                            );
                        }
                    }
                    Err(e) => {
                        notify_error(t("manage.emulators.custom.save_failed"), &e, window, cx);
                        cx.notify();
                    }
                }
            }) {
                tracing::debug!("source dialog closed before repo save finished: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn field(label: SharedString, body: impl IntoElement) -> AnyElement {
        v_flex()
            .w_full()
            .gap_1()
            .child(div().text_xs().font_semibold().child(label))
            .child(body)
            .into_any_element()
    }

    fn render_detected_assets_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let probe = self.probe_result.as_ref()?;
        let theme = cx.theme();
        let (radius, secondary, primary, success) =
            (theme.radius, theme.secondary, theme.primary, theme.success);
        let hairline = hairline_color(cx);
        let ver = probe.latest_version.as_deref().unwrap_or("latest");
        let has_sha =
            probe.suggested_checksums.is_some() || probe.assets.iter().any(|a| a.sha256.is_some());
        let mut chips = h_flex().w_full().gap_1p5().flex_wrap();
        for (ix, asset) in probe.assets.iter().take(6).enumerate() {
            let selected = self.selected_asset.as_deref() == Some(asset.name.as_str());
            let name = asset.name.clone();
            chips = chips.child(
                div()
                    .id(ElementId::Name(format!("probe-asset-{ix}").into()))
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .when(selected, |d| {
                        d.bg(primary.opacity(0.16))
                            .border_color(primary.opacity(0.55))
                            .font_semibold()
                    })
                    .when(!selected, |d| d.border_color(hairline))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let pat = probe::suggest_asset_pattern(&name);
                        this.selected_asset = Some(name.clone());
                        this.asset_regex
                            .update(cx, |s, cx| s.set_value(pat, window, cx));
                        cx.notify();
                    }))
                    .child(asset.name.clone()),
            );
        }
        Some(
            v_flex()
                .w_full()
                .p_2p5()
                .gap_2()
                .rounded(radius)
                .bg(secondary)
                .border_1()
                .border_color(hairline)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(muted_xs(
                            t_args(
                                "manage.emulators.source.detected_assets",
                                &[("version", ver)],
                            ),
                            cx,
                        ))
                        .when(has_sha, |r| {
                            r.child(semantic_pill(t("manage.emulators.tag.sha256"), success, cx))
                        }),
                )
                .child(chips)
                .into_any_element(),
        )
    }

    fn render_repo_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (radius, secondary, primary) = (theme.radius, theme.secondary, theme.primary);
        let hairline = hairline_color(cx);
        let url_ready = !self.repo_url.read(cx).value().trim().is_empty();
        let regex_ready = !self.asset_regex.read(cx).value().trim().is_empty();
        let ready = url_ready && regex_ready && !self.repo_systems.is_empty() && !self.saving;

        let channel_bar = segmented_track(cx).children(
            [
                ReleaseChannel::Stable,
                ReleaseChannel::Prerelease,
                ReleaseChannel::Rolling,
            ]
            .into_iter()
            .map(|ch| {
                let active = self.repo_channel == ch;
                segmented_pill(
                    ElementId::Name(format!("repo-ch-{ch:?}").into()),
                    active,
                    primary,
                    cx,
                )
                .child(channel_label(ch))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.repo_channel = ch;
                    cx.notify();
                }))
            }),
        );

        let detected_panel = self.render_detected_assets_panel(cx);

        let boxes: Vec<AnyElement> = systems::all()
            .iter()
            .map(|s| {
                let id = s.id.clone();
                Checkbox::new(SharedString::from(format!("repo-sys-{}", s.id)))
                    .label(s.name.clone())
                    .checked(self.repo_systems.contains(&s.id))
                    .disabled(self.saving)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        if *on {
                            this.repo_systems.insert(id.clone());
                        } else {
                            this.repo_systems.remove(&id);
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();

        let body = v_flex()
            .w_full()
            .gap_3()
            .child(Self::field(
                t("manage.emulators.source.url"),
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(capsule_text_input(
                        &self.repo_url,
                        self.saving || self.probing,
                        window,
                        cx,
                    )))
                    .child(
                        Button::new("source-repo-detect")
                            .outline()
                            .small()
                            .rounded(PILL)
                            .icon(IconName::Search)
                            .label(t("manage.emulators.source.detect"))
                            .loading(self.probing)
                            .disabled(!url_ready || self.saving)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.detect_repo(window, cx);
                            })),
                    ),
            ))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(channel_bar)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(muted_xs(t("manage.emulators.catalog.tag.track_only"), cx))
                            .child(
                                Switch::new("repo-track-only-sw")
                                    .small()
                                    .checked(self.repo_track_only)
                                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                                        this.repo_track_only = *on;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .when_some(detected_panel, |col, p| col.child(p))
            .child(
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .child(div().flex_1().min_w_0().child(Self::field(
                        t("manage.emulators.custom.name"),
                        capsule_text_input(&self.repo_name, self.saving, window, cx),
                    )))
                    .child(div().flex_1().min_w_0().child(Self::field(
                        t("manage.emulators.source.asset_regex"),
                        capsule_text_input(&self.asset_regex, self.saving, window, cx),
                    ))),
            )
            .child(Self::field(
                t("manage.emulators.source.preserve"),
                capsule_text_input(&self.preserve_input, self.saving, window, cx),
            ))
            .child(Self::field(
                t("manage.emulators.custom.systems"),
                scrollable_viewport(
                    "repo-systems-viewport",
                    dialog_scroll_height(9., 28., window),
                    div()
                        .id("repo-systems-scroll")
                        .size_full()
                        .p_2p5()
                        .overflow_y_scrollbar()
                        .child(
                            div()
                                .grid()
                                .grid_cols(2)
                                .gap_x_4()
                                .gap_y_1p5()
                                .children(boxes),
                        ),
                )
                .rounded(radius)
                .bg(secondary)
                .border_1()
                .border_color(hairline)
                .overflow_hidden(),
            ));

        v_flex()
            .w_full()
            .gap_3p5()
            .child(body)
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("source-repo-cancel")
                            .ghost()
                            .rounded(PILL)
                            .label(t("manage.emulators.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("source-repo-save")
                            .primary()
                            .rounded(PILL)
                            .icon(if self.repo_track_only {
                                IconName::Plus
                            } else {
                                IconName::Download
                            })
                            .label(if self.repo_track_only {
                                t("manage.emulators.catalog.add_button")
                            } else {
                                t("manage.emulators.install")
                            })
                            .loading(self.saving)
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_repo(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for AddSourceDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_ix = match self.tab {
            SourceTab::Repository => 0,
            SourceTab::Portable => 1,
            SourceTab::Local => 2,
        };
        let tabs = CapsuleTabs::new("add-source-tabs")
            .selected_index(selected_ix)
            .child(
                CapsuleTab::new(t("manage.emulators.source.tab.repository"))
                    .icon(IconName::Globe)
                    .debug_selector("source-tab-repository"),
            )
            .child(
                CapsuleTab::new(t("manage.emulators.source.tab.portable"))
                    .icon(IconName::Folder)
                    .debug_selector("source-tab-portable"),
            )
            .child(
                CapsuleTab::new(t("manage.emulators.source.tab.local"))
                    .icon(IconName::HardDrive)
                    .debug_selector("source-tab-local"),
            )
            .on_click(cx.listener(|this, ix: &usize, window, cx| {
                this.tab = match *ix {
                    0 => SourceTab::Repository,
                    1 => SourceTab::Portable,
                    _ => SourceTab::Local,
                };
                if this.tab == SourceTab::Portable {
                    this.scan_portable_dir(window, cx);
                }
                cx.notify();
            }));

        let max_h = dialog_scroll_height(32., 14., window);
        let content: AnyElement = match self.tab {
            SourceTab::Repository => self.render_repo_tab(window, cx),
            SourceTab::Portable => self.render_portable_tab(window, cx),
            // The local form scrolls its fields independently of its actions.
            SourceTab::Local => {
                return v_flex()
                    .debug_selector(|| "add-source-dialog-viewport".into())
                    .w_full()
                    .h(max_h)
                    .gap_3p5()
                    .child(div().flex_shrink_0().child(tabs))
                    .child(
                        div()
                            .debug_selector(|| "add-source-dialog".into())
                            .flex_1()
                            .min_h_0()
                            .child(self.local_form.clone()),
                    )
                    .into_any_element();
            }
        };

        scrollable_viewport(
            "add-source-dialog-viewport",
            max_h,
            v_flex()
                .id("add-source-dialog-scroll")
                .debug_selector(|| "add-source-dialog".into())
                .size_full()
                .overflow_y_scrollbar()
                .pr_1()
                .gap_3p5()
                .child(tabs)
                .child(content),
        )
        .into_any_element()
    }
}
