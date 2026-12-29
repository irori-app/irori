//! First-run onboarding: unified game sources (brand lockup, live language
//! picker, launchers, Steam, stores, opt-in stores, ROMs), install folder with
//! detected drives, and completion leading into the library, the guided tour,
//! or Getting started ([`hub`]).

mod done;
mod folder;
pub(crate) mod found;
mod gdrive;
pub(crate) mod hub;
mod hub_badge;
pub(crate) mod launchers;
mod source_cards;
mod source_state;
mod sources;

use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::TITLE_BAR_HEIGHT;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Pixels, Rems, Render, SharedString, Styled as _, Subscription, Window, div, px, rems,
};
use irori_core::process::CancellationToken;
use irori_core::{LauncherPaths, Paths, Runner, json_store};
use irori_services_backups::BackupsServiceExt as _;
use irori_ui::components::{BrandMark, BrandWordmark};
use irori_ui::focus_zones::{ZoneSlot, register_zone};
#[cfg(test)]
use irori_ui::hooks::ImportSummary;
use irori_ui::i18n::{LANGUAGES, Language, t, t_args};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use crate::common::{PILL, backend_op, notify_error, notify_success, row_between};
pub(crate) use folder::DriveChoice;
use irori_ui::store_cards::{AccountSection, StoreCard, classify_card, store_cards};
#[cfg(test)]
use launchers::import_summary_lines;
use launchers::{Imports, Launcher};

pub(super) fn inset_bg(cx: &App) -> Hsla {
    let t = cx.theme();
    t.muted.opacity(if t.mode.is_dark() { 0.45 } else { 0.60 })
}

pub(super) fn icon_badge(
    icon: Icon,
    size: Rems,
    tone: Option<Hsla>,
    surface: Hsla,
    cx: &App,
) -> Div {
    let c = UiColors::of(cx);
    let (bg, border, fg) = match tone {
        Some(t) => (
            t.opacity(0.14),
            t.opacity(0.32),
            legible(t, &[surface], ICON_CONTRAST, cx),
        ),
        None => (c.muted_bg, c.hairline, c.fg),
    };
    h_flex()
        .size(size)
        .items_center()
        .justify_center()
        .rounded_full()
        .flex_shrink_0()
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(icon.text_color(fg))
}

pub(super) fn success_dot_pill(label: SharedString, surface: Hsla, cx: &App) -> Div {
    let success = UiColors::of(cx).success;
    let fg = legible(success, &[surface], TEXT_CONTRAST, cx);
    h_flex()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(success.opacity(0.14))
        .border_1()
        .border_color(success.opacity(0.32))
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .flex_shrink_0()
        .child(div().size(rems(0.35)).rounded_full().bg(success))
        .child(label)
}

pub(super) fn tonal_accent(btn: Button, surface: Hsla, cx: &App) -> Button {
    let primary = UiColors::of(cx).primary;
    let fg = legible(primary, &[surface], TEXT_CONTRAST, cx);
    btn.ghost()
        .bg(primary.opacity(0.15))
        .border_1()
        .border_color(primary.opacity(0.45))
        .text_color(fg)
        .font_semibold()
}

pub(super) fn outline_pill(id: impl Into<ElementId>, label: SharedString) -> Button {
    Button::new(id).small().outline().rounded(PILL).label(label)
}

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

/// One page of the desktop onboarding flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnboardingStep {
    Sources,
    InstallFolder,
    GoogleDrive,
    Done,
}

/// Default pages when Google Drive OAuth is not configured in this build.
pub(crate) const STEPS: [OnboardingStep; 3] = [
    OnboardingStep::Sources,
    OnboardingStep::InstallFolder,
    OnboardingStep::Done,
];

/// Pages when Google Drive OAuth is configured (inserting Google Drive before Summary).
pub(crate) const STEPS_WITH_GDRIVE: [OnboardingStep; 4] = [
    OnboardingStep::Sources,
    OnboardingStep::InstallFolder,
    OnboardingStep::GoogleDrive,
    OnboardingStep::Done,
];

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
pub(super) fn signed_in_store_names(stores: &[StoreCard]) -> Vec<&str> {
    stores
        .iter()
        .filter(|s| store_is_signed_in(s))
        .map(|s| s.runner.store_name())
        .collect()
}

/// An interface language in the welcome step's picker.
#[derive(Debug, Clone, Copy)]
pub(super) struct LanguageChoice(&'static Language);

impl SelectItem for LanguageChoice {
    type Value = &'static str;

    fn title(&self) -> SharedString {
        self.0.native_name.into()
    }

    fn value(&self) -> &&'static str {
        &self.0.code
    }
}

pub(super) type LanguageSelect = SelectState<Vec<LanguageChoice>>;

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
    /// Detected launchers (Heroic, Lutris, Faugus, Bottles, Playnite), each
    /// with its 1-click import state.
    pub(super) launchers: Imports,
    launcher_paths: LauncherPaths,
    pub(super) stores: Vec<StoreCard>,
    pub(super) disconnecting: BTreeSet<Runner>,
    pub(super) disconnecting_all: bool,
    pub(super) steam_ops: Entity<irori_ui::store_cards::SteamLibraryOps>,
    /// Addable ROM systems detected in common folders.
    pub(super) rom_systems: usize,
    /// Installed emulator engines detected on this computer.
    pub(super) installed_engines: usize,
    pub(super) install_path: String,
    pub(super) drives: Vec<DriveChoice>,
    pub(super) language: Entity<LanguageSelect>,
    pub(super) gdrive_oauth_configured: bool,
    pub(super) gdrive_account: Option<String>,
    pub(super) gdrive_signing_in: Option<CancellationToken>,
    gdrive_sign_in_seq: u64,
    pub(super) gdrive_saves: bool,
    pub(super) gdrive_screenshots: bool,
    pub(super) gdrive_signing_out: bool,
    _subscriptions: Vec<Subscription>,
}

impl Drop for OnboardingView {
    fn drop(&mut self) {
        if let Some(cancel) = self.gdrive_signing_in.take() {
            cancel.cancel();
        }
    }
}

impl EventEmitter<OnboardingEvent> for OnboardingView {}

impl Focusable for OnboardingView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OnboardingView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = Self::with_launchers(Vec::new(), window, cx);
        let default_path = this.install_path.clone();
        // Probe launchers independently of ROM folders and drives so detected
        // launchers appear immediately without blocking on slow mounts.
        this.probe_launchers(window, cx);
        this.probe_startup(default_path, window, cx);
        this
    }

    fn probe_launchers(&self, window: &mut Window, cx: &mut Context<Self>) {
        let found_launchers = launchers::detect_in_background(cx);
        cx.spawn_in(window, async move |this, cx| {
            let found = found_launchers.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.launchers.sync_detected(&found);
                cx.notify();
            });
        })
        .detach();
    }

    /// Construct with an explicit Heroic availability (tests).
    #[cfg(test)]
    pub(crate) fn with_heroic(heroic: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let found = if heroic {
            vec![Launcher::Heroic]
        } else {
            Vec::new()
        };
        Self::with_launchers(found, window, cx)
    }

    /// Construct with an explicit set of detected launchers (tests).
    pub(crate) fn with_launchers(
        found: Vec<Launcher>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let m = models(cx).clone();
        let steam_ops = irori_ui::store_cards::steam_library_ops(cx);
        let app_snapshot = m.settings.read(cx).app.clone();
        let current = language_index(&app_snapshot.ui_language);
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
            cx.observe_in(&m.settings, window, |this, settings, window, cx| {
                let app = settings.read(cx).app.clone();
                this.install_path = app.default_install_path.clone();
                this.stores = store_cards(cx);
                if app.launcher_paths != this.launcher_paths {
                    this.launcher_paths = app.launcher_paths.clone();
                    this.probe_launchers(window, cx);
                }
                cx.notify();
            }),
            cx.observe(&steam_ops, |_, _, cx| cx.notify()),
        ];
        let gdrive_oauth_configured = backend(cx).gdrive_has_builtin_oauth();
        Self {
            focus: cx.focus_handle(),
            ix: 0,
            launchers: Imports::new(&found),
            launcher_paths: app_snapshot.launcher_paths.clone(),
            stores: store_cards(cx),
            disconnecting: BTreeSet::new(),
            disconnecting_all: false,
            steam_ops,
            rom_systems: 0,
            installed_engines: 0,
            install_path: app_snapshot.default_install_path.clone(),
            drives: Vec::new(),
            language,
            gdrive_oauth_configured,
            gdrive_account: None,
            gdrive_signing_in: None,
            gdrive_sign_in_seq: 0,
            gdrive_saves: false,
            gdrive_screenshots: false,
            gdrive_signing_out: false,
            _subscriptions: subscriptions,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_drives(&mut self, drives: Vec<DriveChoice>) {
        self.drives = drives;
    }

    pub(crate) fn steps(&self) -> &'static [OnboardingStep] {
        if self.gdrive_oauth_configured {
            &STEPS_WITH_GDRIVE
        } else {
            &STEPS
        }
    }

    pub(crate) fn step(&self) -> OnboardingStep {
        self.steps()
            .get(self.ix)
            .copied()
            .unwrap_or(OnboardingStep::Done)
    }

    pub(crate) fn next(&mut self, cx: &mut Context<Self>) {
        if self.step() == OnboardingStep::GoogleDrive {
            self.commit_gdrive_step(cx);
        }
        if self.ix + 1 < self.steps().len() {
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
        if ix < self.steps().len() && ix != self.ix {
            if self.step() == OnboardingStep::GoogleDrive && ix > self.ix {
                self.commit_gdrive_step(cx);
            }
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

    fn finish_disconnect(
        &mut self,
        task: irori_ui::BackendTask<anyhow::Result<()>>,
        ok_msg: SharedString,
        err_msg: SharedString,
        clear: impl FnOnce(&mut Self) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                clear(this);
                match result {
                    Ok(()) => notify_success(ok_msg, window, cx),
                    Err(e) => notify_error(err_msg, &e, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn disconnect_store(
        &mut self,
        runner: Runner,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.disconnecting.insert(runner.clone()) {
            return;
        }
        cx.notify();
        let b = backend(cx);
        let store = runner.store_name().to_string();
        let disconnect_runner = runner.clone();
        let task = irori_ui::run(
            cx,
            async move { b.disconnect_store(&disconnect_runner).await },
        );
        self.finish_disconnect(
            task,
            t_args("manage.accounts.disconnected", &[("store", &store)]),
            t_args("manage.accounts.disconnect_failed", &[("store", &store)]),
            move |this| {
                this.disconnecting.remove(&runner);
            },
            window,
            cx,
        );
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
        self.finish_disconnect(
            task,
            t("manage.accounts.disconnected_all"),
            t("manage.accounts.disconnect_all_failed"),
            |this| this.disconnecting_all = false,
            window,
            cx,
        );
    }

    pub(super) fn run_launcher_import(
        &mut self,
        launcher: Launcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        launchers::spawn_import(|v| &mut v.launchers, launcher, self, window, cx);
    }

    pub(super) fn locate_launcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        launchers::spawn_locate_launcher(|v: &mut Self| &mut v.launchers, window, cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key.as_str() == "enter" && self.step() == OnboardingStep::Done {
            self.next(cx);
            cx.stop_propagation();
        }
    }

    fn render_top_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let night = irori_ui::theme::is_irori_night(cx);
        let width = irori_ui::style::visible_size(window).width;
        let compact =
            night && width < window.rem_size() * (if self.steps().len() > 3 { 65. } else { 58. });
        let tiny = compact && width < window.rem_size() * 37.;
        row_between()
            .flex_shrink_0()
            .flex_wrap()
            .gap_3()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(BrandMark::new(rems(2.1)))
                    .when(!compact, |d| d.child(BrandWordmark::new(rems(1.2), c.fg))),
            )
            .child(self.render_stepper(compact, tiny, cx))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1p5()
                    .pl_2p5()
                    .pr_1()
                    .rounded_full()
                    .bg(c.secondary)
                    .border_1()
                    .border_color(c.hairline)
                    .child(
                        Icon::new(IconName::Globe)
                            .xsmall()
                            .flex_shrink_0()
                            .text_color(c.muted),
                    )
                    .child(
                        div()
                            .w(rems(if night && !tiny { 12.2 } else { 9.2 }))
                            .child(Select::new(&self.language).appearance(false).small()),
                    ),
            )
            .into_any_element()
    }
}

/// Maximum height for the scrollable onboarding card viewport inside
/// `visible_size(window).height`, leaving room for the desktop title bar
/// (`2.55 rem`, floor `TITLE_BAR_HEIGHT`), outer vertical padding (`py_4`),
/// persistent header bar, two `gap_3` spacers, and footer controls without clipping.
pub(super) fn max_body_height(visible_height: Pixels, rem: Pixels) -> Pixels {
    let title_bar = (rem * 2.55).max(TITLE_BAR_HEIGHT);
    (visible_height - title_bar - rem * 8.2).max(px(160.))
}

impl Render for OnboardingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        register_zone(ZoneSlot::Content, &self.focus, window, cx);
        let step = self.step();
        let content = match step {
            OnboardingStep::Sources => self.render_sources(window, cx),
            OnboardingStep::InstallFolder => self.render_folder(cx),
            OnboardingStep::GoogleDrive => self.render_gdrive(cx),
            OnboardingStep::Done => self.render_done(cx),
        };
        let last = self.ix + 1 == self.steps().len();
        let hide_footer_skip = last || step == OnboardingStep::GoogleDrive;
        let next_label = match step {
            OnboardingStep::Done => t("manage.onboarding.finish"),
            OnboardingStep::GoogleDrive if self.gdrive_account.is_some() => {
                t("manage.onboarding.gdrive.continue_summary")
            }
            OnboardingStep::Sources
                if irori_ui::theme::is_irori_night(cx)
                    && self.steps().get(self.ix + 1) == Some(&OnboardingStep::InstallFolder) =>
            {
                t("manage.onboarding.steps.folder")
            }
            _ => t("manage.onboarding.continue"),
        };
        let top_bar = self.render_top_bar(window, cx);
        let signed_in_count = self.stores.iter().filter(|s| store_is_signed_in(s)).count();
        let footer_connected: Option<SharedString> = (step == OnboardingStep::Sources
            && signed_in_count > 0)
            .then(|| match signed_in_count {
                1 => t("manage.onboarding.sources.connected_one"),
                n => t_args(
                    "manage.onboarding.sources.connected_other",
                    &[("count", &n.to_string())],
                ),
            });
        let bg = UiColors::of(cx).bg;
        let rem = window.rem_size();
        let visible_h = irori_ui::style::visible_size(window).height;
        let title_bar = (rem * 2.55).max(TITLE_BAR_HEIGHT);
        let content_h = (visible_h - title_bar).max(px(160.));
        let max_body_h = max_body_height(visible_h, rem);
        let nav_btn = |id: &'static str, label: SharedString| {
            Button::new(id)
                .debug_selector(move || id.into())
                .rounded(PILL)
                .label(label)
        };
        let body_scroll = div()
            .id(("onboarding-body-scroll", self.ix))
            .size_full()
            .overflow_y_scrollbar()
            .child(v_flex().p_6().gap_4().child(content));
        div()
            .id("onboarding")
            .track_focus(&self.focus)
            .key_context("Onboarding")
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .justify_center()
            .items_start()
            .overflow_hidden()
            .child(
                div()
                    .w_full()
                    .h(content_h)
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(rems(68.))
                            .px_6()
                            .py_4()
                            .gap_3p5()
                            .child(top_bar)
                            .child(
                                // Keep `max_h` outside `overflow_y_scrollbar()` and keep `surface_box`
                                // outside the scroll container so its border stays intact while scrolling.
                                v_flex()
                                    .debug_selector(|| "onboarding-body".into())
                                    .w_full()
                                    .max_h(max_body_h)
                                    .child(
                                        irori_ui::surface::surface_box(cx)
                                            .debug_selector(|| "onboarding-card".into())
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .w_full()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .w_full()
                                                    .overflow_hidden()
                                                    .child(body_scroll),
                                            ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_2p5()
                                    .when(!hide_footer_skip, |row| {
                                        row.child(
                                            nav_btn("onboarding-skip", t("manage.onboarding.skip"))
                                                .ghost()
                                                .on_click(
                                                    cx.listener(|this, _, _, cx| this.finish(cx)),
                                                ),
                                        )
                                    })
                                    .child(div().flex_1())
                                    .when_some(footer_connected, |row, status| {
                                        row.child(success_dot_pill(status, bg, cx))
                                    })
                                    .when(self.ix > 0, |this| {
                                        this.child(
                                            nav_btn("onboarding-back", t("manage.onboarding.back"))
                                                .outline()
                                                .on_click(
                                                    cx.listener(|this, _, _, cx| this.back(cx)),
                                                ),
                                        )
                                    })
                                    .child(
                                        nav_btn("onboarding-next", next_label)
                                            .primary()
                                            .on_click(cx.listener(|this, _, _, cx| this.next(cx))),
                                    ),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
impl OnboardingView {
    pub(crate) fn seed_drives_for_test(
        &mut self,
        drives: Vec<DriveChoice>,
        cx: &mut Context<Self>,
    ) {
        self.drives = drives;
        cx.notify();
    }

    pub(crate) fn step_for_test(&self) -> OnboardingStep {
        self.step()
    }

    pub(crate) fn install_path_for_test(&self) -> &str {
        &self.install_path
    }

    pub(crate) fn set_gdrive_oauth_configured_for_test(
        &mut self,
        configured: bool,
        cx: &mut Context<Self>,
    ) {
        self.gdrive_oauth_configured = configured;
        if self.ix >= self.steps().len() {
            self.ix = self.steps().len() - 1;
        }
        cx.notify();
    }

    pub(crate) fn set_gdrive_signed_in_for_test(
        &mut self,
        email: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.gdrive_account = email;
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
