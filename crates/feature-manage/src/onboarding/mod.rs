//! First-run onboarding: welcome (brand lockup, live language picker, OS-aware
//! feature highlights), unified game sources (launchers, Steam, stores, opt-in
//! stores, ROMs), install folder with detected drives, and completion leading
//! into the library, the guided tour, or Getting started ([`hub`]).

mod folder;
pub(crate) mod found;
pub(crate) mod hub;
pub(crate) mod launchers;
mod sources;
mod welcome;

use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, PathPromptOptions,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px, rems,
};
use irori_core::settings::same_folder;
use irori_core::util::format_bytes;
use irori_core::{Paths, Runner, json_store};
use irori_ui::hooks::{self, ImportSummary};
use irori_ui::i18n::{LANGUAGES, Language, t, t_args};
use irori_ui::{Route, backend, models, navigate};

use crate::accounts::{AccountSection, StoreCard, classify_card, store_cards};
use crate::common::{backend_op, card, notify_error, notify_success};
pub(crate) use folder::DriveChoice;
use launchers::{Imports, Launcher};

fn marker_file() -> PathBuf {
    Paths::get().state_dir().join("onboarding-done")
}

/// Whether the shell should show [`OnboardingView`] instead of the library:
/// no store is logged in and onboarding was never completed or skipped.
pub fn should_show_onboarding(cx: &App) -> bool {
    !models(cx).accounts.read(cx).any_logged_in() && !marker_file().exists()
}

/// Record that onboarding was completed or skipped, so it is not shown again.
pub fn mark_onboarding_done() -> anyhow::Result<()> {
    json_store::write_bytes(&marker_file(), b"done\n")
}

/// Emitted by [`OnboardingView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingEvent {
    /// The user finished or skipped onboarding; the marker is written and the
    /// navigator points at the library.
    Finished,
}

/// One page of the fixed 4-step desktop onboarding flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnboardingStep {
    Welcome,
    Sources,
    InstallFolder,
    Done,
}

/// Pages in fixed order so background detection never shifts the step count.
pub(crate) const STEPS: [OnboardingStep; 4] = [
    OnboardingStep::Welcome,
    OnboardingStep::Sources,
    OnboardingStep::InstallFolder,
    OnboardingStep::Done,
];

pub(super) enum ImportState {
    Idle,
    Running,
    Done(ImportSummary),
    Failed(SharedString),
}

/// Whether a store card has an actually signed-in account. Local sentinels
/// (such as Steam on disk with `account_id: "local"` and no signed-in
/// `StoreAccount`) do not count as signed in.
pub(super) fn store_is_signed_in(card: &StoreCard) -> bool {
    card.accounts.iter().any(|a| a.signed_in)
}

/// Display label for a signed-in store card, or `None` when not signed in.
pub(super) fn signed_in_display_name(card: &StoreCard) -> Option<String> {
    if !store_is_signed_in(card) {
        return None;
    }
    card.accounts
        .iter()
        .find(|a| a.signed_in)
        .map(|a| a.display_name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .or_else(|| card.user.clone())
}

/// Names of stores with an actually signed-in account (used in tests).
#[cfg(test)]
pub(super) fn signed_in_store_names(stores: &[StoreCard]) -> Vec<&'static str> {
    stores
        .iter()
        .filter(|s| store_is_signed_in(s))
        .map(|s| s.runner.store_name())
        .collect()
}

/// One line per kind of data the import brought over; empty when nothing
/// needed importing.
pub(super) fn import_summary_lines(s: &ImportSummary) -> Vec<SharedString> {
    let mut lines = Vec::new();
    if !s.stores.is_empty() {
        lines.push(t_args(
            "manage.onboarding.import.summary.stores",
            &[("stores", &s.stores.join(", "))],
        ));
    }
    let count = |n: usize| n.to_string();
    match s.games_with_settings {
        0 => {}
        1 => lines.push(t("manage.onboarding.import.summary.settings_one")),
        n => lines.push(t_args(
            "manage.onboarding.import.summary.settings_other",
            &[("count", &count(n))],
        )),
    }
    match s.favourites {
        0 => {}
        1 => lines.push(t("manage.onboarding.import.summary.favourites_one")),
        n => lines.push(t_args(
            "manage.onboarding.import.summary.favourites_other",
            &[("count", &count(n))],
        )),
    }
    match s.categories {
        0 => {}
        1 => lines.push(t("manage.onboarding.import.summary.categories_one")),
        n => lines.push(t_args(
            "manage.onboarding.import.summary.categories_other",
            &[("count", &count(n))],
        )),
    }
    lines
}

/// An interface language in the welcome step's picker.
#[derive(Debug, Clone, Copy)]
struct LanguageChoice(&'static Language);

impl SelectItem for LanguageChoice {
    type Value = &'static str;

    fn title(&self) -> SharedString {
        self.0.native_name.into()
    }

    fn value(&self) -> &&'static str {
        &self.0.code
    }
}

type LanguageSelect = SelectState<Vec<LanguageChoice>>;

/// Index of `code` in [`LANGUAGES`]; unknown codes select English.
fn language_index(code: &str) -> usize {
    let resolved = irori_ui::i18n::resolve_locale(code);
    LANGUAGES
        .iter()
        .position(|l| l.code == resolved)
        .unwrap_or(0)
}

/// The first-run flow. Emits [`OnboardingEvent::Finished`] when done.
pub struct OnboardingView {
    focus: FocusHandle,
    ix: usize,
    pub(super) import: ImportState,
    /// Heroic data exists (its import row shows in Sources).
    pub(super) heroic: bool,
    /// Other launchers with data here, each with its 1-click import.
    pub(super) launchers: Imports,
    pub(super) stores: Vec<StoreCard>,
    pub(super) disconnecting: BTreeSet<Runner>,
    pub(super) disconnecting_all: bool,
    pub(super) steam_ops: Entity<crate::steam_library::SteamLibraryOps>,
    /// Addable ROM systems detected in common folders.
    pub(super) rom_systems: usize,
    pub(super) install_path: String,
    pub(super) drives: Vec<DriveChoice>,
    language: Entity<LanguageSelect>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OnboardingEvent> for OnboardingView {}

impl Focusable for OnboardingView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OnboardingView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = Self::with_heroic(hooks::heroic_detected(), window, cx);
        let default_path = this.install_path.clone();
        // Probe launchers, common ROM folders, and writable drives off the UI
        // thread while the Welcome screen shows.
        let found_launchers = launchers::detect_in_background(cx);
        let b = backend(cx);
        let probe = irori_ui::run(cx, async move {
            let rom_systems = b.rom_sources().await.1.add.len();
            let drives = b
                .spawn_blocking(move || folder::probe_drives(default_path))
                .await
                .unwrap_or_default();
            Ok((rom_systems, drives))
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = found_launchers.await.unwrap_or_default();
            let (rom_systems, drives) = probe.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.launchers = Imports::new(&found);
                this.rom_systems = rom_systems;
                this.drives = drives;
                cx.notify();
            });
        })
        .detach();
        this
    }

    /// Construct with an explicit Heroic availability (tests).
    pub(crate) fn with_heroic(heroic: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let m = models(cx).clone();
        let steam_ops = crate::steam_library::steam_library_ops(cx);
        let current = language_index(&m.settings.read(cx).app.ui_language);
        let choices: Vec<LanguageChoice> = LANGUAGES.iter().map(LanguageChoice).collect();
        let language = cx.new(|cx| {
            SelectState::new(choices, Some(IndexPath::default().row(current)), window, cx)
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &language,
                window,
                |_, _, e: &SelectEvent<Vec<LanguageChoice>>, _, cx| {
                    let SelectEvent::Confirm(Some(code)) = e else {
                        return;
                    };
                    let code = code.to_string();
                    // The shell applies `ui_language` live when settings change.
                    backend_op(cx, move |b| b.settings.update_app(|s| s.ui_language = code));
                },
            ),
            cx.observe(&m.accounts, |this, _, cx| {
                this.stores = store_cards(cx);
                cx.notify();
            }),
            cx.observe(&m.library, |this, _, cx| {
                this.stores = store_cards(cx);
                cx.notify();
            }),
            cx.observe(&m.settings, |this, settings, cx| {
                this.install_path = settings.read(cx).app.default_install_path.clone();
                this.stores = store_cards(cx);
                cx.notify();
            }),
            cx.observe(&steam_ops, |_, _, cx| cx.notify()),
        ];
        Self {
            focus: cx.focus_handle(),
            ix: 0,
            import: ImportState::Idle,
            heroic,
            launchers: Imports::default(),
            stores: store_cards(cx),
            disconnecting: BTreeSet::new(),
            disconnecting_all: false,
            steam_ops,
            rom_systems: 0,
            install_path: m.settings.read(cx).app.default_install_path.clone(),
            drives: Vec::new(),
            language,
            _subscriptions: subscriptions,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_drives(&mut self, drives: Vec<DriveChoice>) {
        self.drives = drives;
    }

    pub(crate) fn step(&self) -> OnboardingStep {
        STEPS.get(self.ix).copied().unwrap_or(OnboardingStep::Done)
    }

    pub(crate) fn next(&mut self, cx: &mut Context<Self>) {
        if self.ix + 1 < STEPS.len() {
            self.ix += 1;
            cx.notify();
        } else {
            self.finish(cx);
        }
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if self.ix > 0 {
            self.ix -= 1;
            cx.notify();
        }
    }

    fn go_to_step(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < STEPS.len() && ix != self.ix {
            self.ix = ix;
            cx.notify();
        }
    }

    fn connected_source_labels(&self) -> Vec<String> {
        self.stores
            .iter()
            .filter(|s| classify_card(s) == AccountSection::Connected)
            .map(|s| {
                if s.runner == Runner::Steam
                    && !store_is_signed_in(s)
                    && let Some(client) = s.steam_client.as_ref().filter(|c| c.read_at.is_some())
                {
                    return format!("Steam ({})", client.games);
                }
                s.runner.store_name().to_string()
            })
            .collect()
    }

    pub(crate) fn finish(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = mark_onboarding_done() {
            tracing::warn!("saving onboarding state: {e:#}");
        }
        if self
            .stores
            .iter()
            .any(|s| classify_card(s) == AccountSection::Connected)
        {
            irori_ui::models::refresh_library(false, cx);
        }
        cx.emit(OnboardingEvent::Finished);
        navigate(Route::Library, cx);
    }

    pub(super) fn disconnect_store(
        &mut self,
        runner: Runner,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.disconnecting.insert(runner) {
            return;
        }
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.disconnect_store(runner).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.disconnecting.remove(&runner);
                match result {
                    Ok(()) => notify_success(
                        t_args(
                            "manage.accounts.disconnected",
                            &[("store", runner.store_name())],
                        ),
                        window,
                        cx,
                    ),
                    Err(e) => notify_error(
                        t_args(
                            "manage.accounts.disconnect_failed",
                            &[("store", runner.store_name())],
                        ),
                        &e,
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn disconnect_all_stores(
        &mut self,
        runners: Vec<Runner>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if runners.is_empty() || self.disconnecting_all {
            return;
        }
        self.disconnecting_all = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.disconnect_all_stores(&runners).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.disconnecting_all = false;
                match result {
                    Ok(()) => notify_success(t("manage.accounts.disconnected_all"), window, cx),
                    Err(e) => {
                        notify_error(t("manage.accounts.disconnect_all_failed"), &e, window, cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn run_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.import, ImportState::Running) {
            return;
        }
        self.import = ImportState::Running;
        cx.notify();
        let task = hooks::import_from_heroic(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.import = match result {
                    Ok(summary) => {
                        irori_ui::models::refresh_library(false, cx);
                        ImportState::Done(summary)
                    }
                    Err(e) => ImportState::Failed(format!("{e:#}").into()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn run_launcher_import(
        &mut self,
        launcher: Launcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.launchers.start(launcher, cx) else {
            return;
        };
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Ok(summary) = &result {
                    irori_ui::models::refresh_library(false, cx);
                    irori_ui::lutris_summary::open_lutris_summary(summary.clone(), window, cx);
                }
                this.launchers.finish(launcher, result);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.onboarding.folder.prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path = path.to_string_lossy().into_owned();
            let _ = this.update_in(cx, |this, _, cx| {
                this.install_path = path.clone();
                cx.notify();
                backend_op(cx, move |b| {
                    b.settings.update_app(|s| s.default_install_path = path)
                });
            });
        })
        .detach();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key.as_str() == "enter"
            && matches!(self.step(), OnboardingStep::Welcome | OnboardingStep::Done)
        {
            self.next(cx);
            cx.stop_propagation();
        }
    }

    fn render_done(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, bg, secondary, primary, radius) = (
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.secondary,
            theme.primary,
            theme.radius,
        );
        let connected = self.connected_source_labels();
        let subtitle = if connected.is_empty() {
            t("manage.onboarding.done.no_stores")
        } else {
            t("manage.onboarding.done.connected_subtitle")
        };
        let sources_value: SharedString = if connected.is_empty() {
            t("manage.onboarding.done.summary_none")
        } else {
            connected.join(", ").into()
        };
        let folder_value = self
            .drives
            .iter()
            .find(|d| same_folder(&self.install_path, &d.path))
            .and_then(|d| d.free.map(|f| format!("{} ({})", d.path, format_bytes(f))))
            .unwrap_or_else(|| self.install_path.clone());
        let lang_code = models(cx).settings.read(cx).app.ui_language.clone();
        let lang_name = LANGUAGES[language_index(&lang_code)].native_name;
        let palette_keys = if cfg!(target_os = "macos") {
            "⌘K"
        } else {
            "Ctrl+K"
        };

        let summary_box = |label: SharedString, value: SharedString| {
            v_flex()
                .flex_1()
                .min_w(rems(11.))
                .gap_1()
                .p_3()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(bg)
                .child(div().text_xs().text_color(muted).child(label))
                .child(div().text_xs().font_semibold().truncate().child(value))
        };

        let action_card =
            |id: &'static str, icon: IconName, title: SharedString, desc: SharedString| {
                h_flex()
                    .id(id)
                    .debug_selector(move || id.into())
                    .flex_1()
                    .min_w(rems(15.))
                    .items_start()
                    .gap_3()
                    .p_3p5()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(secondary).border_color(primary.opacity(0.5)))
                    .child(
                        div()
                            .flex_shrink_0()
                            .p_2()
                            .rounded(radius)
                            .bg(secondary)
                            .child(Icon::new(icon).small().text_color(primary)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_sm().font_semibold().child(title))
                            .child(div().text_xs().text_color(muted).child(desc)),
                    )
            };

        v_flex()
            .gap_5()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex().child(
                            Tag::success()
                                .xsmall()
                                .child(t("manage.onboarding.steps.done")),
                        ),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .child(t("manage.onboarding.done.title")),
                    )
                    .child(div().text_sm().text_color(muted).child(subtitle)),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2p5()
                    .child(summary_box(
                        t("manage.onboarding.done.summary_sources"),
                        sources_value,
                    ))
                    .child(summary_box(
                        t("manage.onboarding.done.summary_folder"),
                        folder_value.into(),
                    ))
                    .child(summary_box(
                        t("manage.onboarding.done.summary_language"),
                        lang_name.into(),
                    )),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        action_card(
                            "onboarding-take-tour",
                            IconName::Compass,
                            t("manage.onboarding.done.take_tour"),
                            t("manage.onboarding.done.take_tour_desc"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.finish(cx);
                            irori_ui::tour::start(window, cx);
                        })),
                    )
                    .child(
                        action_card(
                            "onboarding-getting-started",
                            IconName::Sparkles,
                            t("manage.onboarding.done.getting_started"),
                            t("manage.onboarding.done.getting_started_desc"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.finish(cx);
                            hub::open_getting_started(window, cx);
                        })),
                    ),
            )
            .child(
                div()
                    .p_3()
                    .rounded(radius)
                    .bg(secondary)
                    .border_1()
                    .border_color(border)
                    .text_xs()
                    .text_color(muted)
                    .child(t_args(
                        "manage.onboarding.done.tip",
                        &[("keys", palette_keys)],
                    )),
            )
            .into_any_element()
    }

    fn render_stepper(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (primary, primary_fg, secondary, border, fg, muted) = (
            theme.primary,
            theme.primary_foreground,
            theme.secondary,
            theme.border,
            theme.foreground,
            theme.muted_foreground,
        );
        h_flex()
            .flex_shrink_0()
            .gap_3()
            .children(STEPS.iter().enumerate().map(|(i, s)| {
                let done = i < self.ix;
                let active = i == self.ix;
                let label = match s {
                    OnboardingStep::Welcome => t("manage.onboarding.steps.welcome"),
                    OnboardingStep::Sources => t("manage.onboarding.steps.sources"),
                    OnboardingStep::InstallFolder => t("manage.onboarding.steps.folder"),
                    OnboardingStep::Done => t("manage.onboarding.steps.done"),
                };
                let badge: AnyElement = if done {
                    Icon::new(IconName::Check)
                        .xsmall()
                        .text_color(primary_fg)
                        .into_any_element()
                } else {
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(if active { primary_fg } else { muted })
                        .child((i + 1).to_string())
                        .into_any_element()
                };
                v_flex()
                    .id(("onboarding-step", i))
                    .debug_selector(move || format!("onboarding-step-{i}"))
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to_step(i, cx)))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                div()
                                    .w_5()
                                    .h_5()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .when(done || active, |d| d.bg(primary))
                                    .when(!done && !active, |d| {
                                        d.bg(secondary).border_1().border_color(border)
                                    })
                                    .child(badge),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .text_color(if active || done { fg } else { muted })
                                    .when(active, |d| d.font_semibold())
                                    .child(label),
                            ),
                    )
                    .child(div().w_full().h_1().rounded_full().bg(if i <= self.ix {
                        primary
                    } else {
                        border
                    }))
            }))
            .into_any_element()
    }
}

impl Render for OnboardingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let step = self.step();
        let content = match step {
            OnboardingStep::Welcome => self.render_welcome(cx),
            OnboardingStep::Sources => self.render_sources(window, cx),
            OnboardingStep::InstallFolder => self.render_folder(cx),
            OnboardingStep::Done => self.render_done(cx),
        };
        let last = self.ix + 1 == STEPS.len();
        let next_label = match step {
            OnboardingStep::Welcome => t("manage.onboarding.get_started"),
            OnboardingStep::Done => t("manage.onboarding.finish"),
            _ => t("manage.onboarding.continue"),
        };
        let stepper = self.render_stepper(cx);
        let footer_status: Option<SharedString> = (step == OnboardingStep::Sources).then(|| {
            let count = self.connected_source_labels().len();
            match count {
                0 => t("manage.onboarding.sources.none_connected"),
                1 => t("manage.onboarding.sources.connected_one"),
                n => t_args(
                    "manage.onboarding.sources.connected_other",
                    &[("count", &n.to_string())],
                ),
            }
        });
        let muted = cx.theme().muted_foreground;
        let max_body_h = (window.viewport_size().height - window.rem_size() * 10.5).max(px(160.));
        div()
            .id("onboarding")
            .track_focus(&self.focus)
            .key_context("Onboarding")
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .justify_center()
            .items_start()
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(48.))
                    .px_6()
                    .py_5()
                    .gap_4()
                    .child(stepper)
                    .child(
                        div()
                            .id("onboarding-body")
                            .debug_selector(|| "onboarding-body".into())
                            .max_h(max_body_h)
                            .overflow_y_scrollbar()
                            .child(
                                card(cx)
                                    .debug_selector(|| "onboarding-card".into())
                                    .p_6()
                                    .gap_4()
                                    .child(content),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2p5()
                            .child(
                                Button::new("onboarding-skip")
                                    .debug_selector(|| "onboarding-skip".into())
                                    .ghost()
                                    .label(t("manage.onboarding.skip"))
                                    .when(last, |b| b.disabled(true))
                                    .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                            )
                            .child(div().flex_1())
                            .when_some(footer_status, |row, status| {
                                row.child(div().text_xs().text_color(muted).child(status))
                            })
                            .when(self.ix > 0, |this| {
                                this.child(
                                    Button::new("onboarding-back")
                                        .debug_selector(|| "onboarding-back".into())
                                        .label(t("manage.onboarding.back"))
                                        .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                                )
                            })
                            .child(
                                Button::new("onboarding-next")
                                    .debug_selector(|| "onboarding-next".into())
                                    .primary()
                                    .label(next_label)
                                    .on_click(cx.listener(|this, _, _, cx| this.next(cx))),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboarding_always_has_four_fixed_steps() {
        assert_eq!(
            STEPS,
            [
                OnboardingStep::Welcome,
                OnboardingStep::Sources,
                OnboardingStep::InstallFolder,
                OnboardingStep::Done,
            ]
        );
    }

    #[test]
    fn import_summary_wording() {
        crate::i18n::register();
        let s = ImportSummary {
            stores: vec!["GOG".into(), "Epic Games".into()],
            games_with_settings: 3,
            favourites: 0,
            categories: 1,
        };
        assert_eq!(
            import_summary_lines(&s),
            vec![
                SharedString::from("Accounts and installed games: GOG, Epic Games"),
                SharedString::from("Settings for 3 games"),
                SharedString::from("1 category"),
            ]
        );
        assert!(import_summary_lines(&ImportSummary::default()).is_empty());
    }

    #[test]
    fn language_index_falls_back() {
        assert_eq!(LANGUAGES[language_index("pt_BR")].code, "pt_BR");
        assert_eq!(LANGUAGES[language_index("pt-BR")].code, "pt_BR");
        assert_eq!(LANGUAGES[language_index("de_AT")].code, "de");
        assert_eq!(language_index("xx"), 0);
    }

    #[test]
    fn steam_local_sentinel_is_not_treated_as_signed_in() {
        use irori_core::{MAIN_ACCOUNT, Runner, StoreAccount};

        let make_card =
            |runner: Runner, user: Option<&str>, accounts: Vec<StoreAccount>| StoreCard {
                runner,
                user: user.map(str::to_string),
                games: 0,
                installed: 0,
                disabled: false,
                steam_local: true,
                expired: None,
                local: !runner.has_account(),
                accounts,
                can_add: false,
                steam_client: None,
                steam_hidden: None,
                steam_hidden_chip: None,
                steam_waiting: None,
                xbox_live_connected: false,
            };

        // Steam installed on disk returns UserInfo { account_id: "local", display_name: "" },
        // which `store_cards` maps into `user: Some("Signed in")` while `accounts` stays empty.
        let steam_local = make_card(Runner::Steam, Some("Signed in"), Vec::new());
        assert!(!store_is_signed_in(&steam_local));
        assert!(signed_in_display_name(&steam_local).is_none());

        // Even if a local sentinel account entry is present with signed_in: false, it never counts.
        let steam_local_entry = make_card(
            Runner::Steam,
            Some("Signed in"),
            vec![StoreAccount {
                slot: MAIN_ACCOUNT.into(),
                account_id: "local".into(),
                display_name: String::new(),
                signed_in: false,
                ..Default::default()
            }],
        );
        assert!(!store_is_signed_in(&steam_local_entry));
        assert!(signed_in_display_name(&steam_local_entry).is_none());
        assert!(signed_in_store_names(&[steam_local.clone(), steam_local_entry]).is_empty());

        // A genuinely signed-in Steam account counts in Steps 2 and 4.
        let steam_signed_in = make_card(
            Runner::Steam,
            Some("Gordon"),
            vec![StoreAccount {
                slot: MAIN_ACCOUNT.into(),
                account_id: "76561197960265729".into(),
                display_name: "Gordon".into(),
                signed_in: true,
                ..Default::default()
            }],
        );
        assert!(store_is_signed_in(&steam_signed_in));
        assert_eq!(
            signed_in_display_name(&steam_signed_in).as_deref(),
            Some("Gordon")
        );
        assert_eq!(
            signed_in_store_names(&[steam_local, steam_signed_in]),
            vec!["Steam"]
        );
    }
}
