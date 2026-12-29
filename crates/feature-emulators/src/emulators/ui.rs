//! Shared UI primitives, status helpers, and catalog constants for the
//! Emulators page and its focused dialogs.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Pixels, Rems,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Task, Window, div, rems,
    rgb,
};
use irori_engines::bios::{DetectedBiosFolder, FileState, SystemBios, SystemState};
use irori_engines::releases::{self, Release};
use irori_engines::{EngineManifest, EngineRef, Host, Origin, ReleaseChannel, systems};
use irori_services::EngineStatus;
use irori_ui::components::{
    ConfirmModalSpec, ModalBodyFn, ModalFooterFn, PillTone, SystemLogo, clamped_modal_width,
    open_confirm_modal, pill_div,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, visible_size};
use irori_ui::surface::{hairline_color, hover_wash, icon_halo};
use irori_ui::theme::UiColors;

use super::PROGRESS_TICK;
use super::ops::{EngineOps, InstallTarget, OpLive, start_install};
use crate::common::{PILL, info_tip, muted_xs, plain_tooltip};
use crate::format;

/// Preferred showcase order for the platform grid (most popular consoles first).
pub(super) const SHOWCASE_ORDER: &[&str] = &[
    "ps2",
    "psx",
    "ps3",
    "psp",
    "gba",
    "nds",
    "3ds",
    "n64",
    "snes",
    "gamecube",
    "wii",
    "gb",
    "gbc",
    "genesis",
    "dreamcast",
    "nes",
    "switch",
    "wiiu",
    "xbox",
    "ps4",
    "ps5",
    "psvita",
    "sms",
    "gamegear",
    "segacd",
    "pce",
    "arcade",
    "dos",
    "win3x",
    "win9x",
    "apple2gs",
    "dreamm",
    "scummvm",
    "if",
    "doom",
];

pub(super) fn showcase_rank(id: &str) -> usize {
    SHOWCASE_ORDER
        .iter()
        .position(|s| *s == id)
        .unwrap_or(usize::MAX)
}

pub(super) fn system_name(id: &str) -> String {
    systems::get(id).map_or_else(|| id.to_string(), |s| s.name.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MakerFilter {
    All,
    Sony,
    Nintendo,
    Sega,
    Microsoft,
    PcAndArcade,
}

impl MakerFilter {
    pub(super) const ALL: [Self; 6] = [
        Self::All,
        Self::Sony,
        Self::Nintendo,
        Self::Sega,
        Self::Microsoft,
        Self::PcAndArcade,
    ];

    pub(crate) fn matches(self, maker: &str) -> bool {
        match self {
            Self::All => true,
            Self::Sony => maker == "Sony",
            Self::Nintendo => maker == "Nintendo",
            Self::Sega => maker == "Sega",
            Self::Microsoft => maker == "Microsoft",
            Self::PcAndArcade => !matches!(maker, "Sony" | "Nintendo" | "Sega" | "Microsoft"),
        }
    }

    pub(super) fn label(self) -> SharedString {
        match self {
            Self::All => t("manage.emulators.filter.all"),
            Self::Sony => SharedString::new_static("Sony"),
            Self::Nintendo => SharedString::new_static("Nintendo"),
            Self::Sega => SharedString::new_static("Sega"),
            Self::Microsoft => SharedString::new_static("Microsoft"),
            Self::PcAndArcade => t("manage.emulators.filter.pc_arcade"),
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::All => "maker-filter-all",
            Self::Sony => "maker-filter-sony",
            Self::Nintendo => "maker-filter-nintendo",
            Self::Sega => "maker-filter-sega",
            Self::Microsoft => "maker-filter-microsoft",
            Self::PcAndArcade => "maker-filter-pc-arcade",
        }
    }
}

/// Render a bundled console logo or fall back to its short monogram badge.
pub(super) fn themed_system_logo(
    id: &str,
    w: Rems,
    h: Rems,
    short: &str,
    compact: bool,
    cx: &App,
) -> AnyElement {
    SystemLogo::of(id, w, h)
        .map(IntoElement::into_any_element)
        .unwrap_or_else(|| system_monogram(short, compact, cx).into_any_element())
}

/// Clamp a scrollable dialog body's target rem height against the visible
/// window height (minus dialog header/footer/padding `chrome_rem`).
pub(super) fn dialog_scroll_height(target_rem: f32, chrome_rem: f32, window: &Window) -> Pixels {
    let rem = window.rem_size();
    (rem * target_rem).min((visible_size(window).height - rem * chrome_rem).max(rem * 8.))
}

/// Keep `max_h` outside `overflow_y_scrollbar()` so `Scrollable` scrolls vertically.
pub(super) fn scrollable_viewport(
    debug_id: &'static str,
    max_h: Pixels,
    scrollable: impl IntoElement,
) -> Div {
    v_flex()
        .debug_selector(move || debug_id.into())
        .w_full()
        .max_h(max_h)
        .child(
            v_flex()
                .flex_1()
                .w_full()
                .overflow_hidden()
                .child(div().flex_1().w_full().overflow_hidden().child(scrollable)),
        )
}

/// Close the current dialog and open a follow-up modal on the next tick.
pub(super) fn close_then_open(
    window: &mut Window,
    cx: &mut App,
    open: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    let handle = window.window_handle();
    window.close_dialog(cx);
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, cx| open(window, cx));
    });
}

/// Configuration for [`open_titled_dialog`].
pub(super) struct TitledDialog {
    pub width_rem: f32,
    pub icon: IconName,
    pub tone: PillTone,
    pub title: SharedString,
    pub tip: Option<(&'static str, SharedString)>,
}

/// Open a titled modal dialog with responsive width clamping, icon halo, optional tooltip, and optional footer.
pub(super) fn open_titled_dialog(
    spec: TitledDialog,
    body: ModalBodyFn,
    footer: Option<ModalFooterFn>,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let width = clamped_modal_width(spec.width_rem, window);
    irori_ui::components::open_dialog(window, cx, move |d, window, cx| {
        let accent = spec.tone.accent(cx).unwrap_or(cx.theme().primary);
        let header = h_flex()
            .items_center()
            .gap_2p5()
            .min_w_0()
            .child(icon_halo(spec.icon, accent, rems(1.9), cx))
            .child(div().min_w_0().truncate().child(spec.title.clone()))
            .when_some(spec.tip.clone(), |row, (key, text)| {
                row.child(info_tip(key, text, cx))
            });
        let d = d.title(header).width(width).child(body(window, cx));
        match footer.as_ref() {
            Some(f) => d.footer(f(window, cx)),
            None => d,
        }
    });
}

/// Styled destructive confirmation dialog backed by [`open_confirm_modal`].
pub(super) fn confirm_danger_dialog(
    id_prefix: &'static str,
    title: SharedString,
    description: SharedString,
    confirm_label: SharedString,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    open_confirm_modal(
        ConfirmModalSpec::destructive(
            id_prefix,
            title,
            description,
            t("manage.emulators.cancel"),
            confirm_label,
        ),
        Rc::new(on_confirm),
        window,
        cx,
    );
}

/// Prompt for files or directories and invoke `on_pick` when non-empty paths are chosen.
pub(super) fn prompt_paths<T: 'static>(
    files: bool,
    directories: bool,
    multiple: bool,
    prompt: SharedString,
    window: &mut Window,
    cx: &mut Context<T>,
    on_pick: impl FnOnce(&mut T, Vec<std::path::PathBuf>, &mut Window, &mut Context<T>) + 'static,
) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files,
        directories,
        multiple,
        prompt: Some(prompt),
    });
    cx.spawn_in(window, async move |this, cx| {
        if let Ok(Ok(Some(paths))) = rx.await
            && !paths.is_empty()
        {
            let _ = this.update_in(cx, |this, window, cx| on_pick(this, paths, window, cx));
        }
    })
    .detach();
}

/// Truncated extra-small semibold label.
pub(super) fn label_xs(text: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .font_semibold()
        .truncate()
        .child(text.into())
}

/// Compact xsmall capsule button; callers chain variant (`.outline()`/`.primary()`/`.ghost()`), icon, size, or state.
pub(super) fn btn(id: impl Into<ElementId>, label: SharedString) -> Button {
    Button::new(id).xsmall().rounded(PILL).label(label)
}

/// Compact xsmall ghost icon-only capsule button with tooltip and accessibility label.
pub(super) fn icon_btn(id: impl Into<ElementId>, icon: IconName, tip: SharedString) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .compact()
        .rounded(PILL)
        .icon(icon)
        .tooltip(tip.clone())
        .accessibility_label(tip)
}

/// Outline capsule button that closes the active dialog.
pub(super) fn close_btn(id: &'static str, label: SharedString) -> Button {
    Button::new(id)
        .outline()
        .rounded(PILL)
        .label(label)
        .on_click(|_, window, cx| window.close_dialog(cx))
}

/// Centered loading spinner for modal and panel initial states.
pub(super) fn spinner_center() -> Div {
    h_flex()
        .w_full()
        .py_8()
        .justify_center()
        .child(Spinner::new())
}

/// Surface-bordered rounded row container shared across platform, BIOS, and core lists.
pub(super) fn surface_row(id: ElementId, border: Hsla, cx: &App) -> Stateful<Div> {
    let c = UiColors::of(cx);
    h_flex()
        .id(id)
        .w_full()
        .px_3()
        .py_2()
        .gap_3()
        .items_center()
        .justify_between()
        .rounded(cx.theme().radius)
        .bg(c.secondary)
        .border_1()
        .border_color(border)
}

/// Framed console logo container shared by platform and BIOS dialogs.
pub(super) fn logo_frame(w: Rems, h: Rems, logo: AnyElement, cx: &App) -> Div {
    let c = UiColors::of(cx);
    h_flex()
        .w(w)
        .h(h)
        .px_1p5()
        .rounded(cx.theme().radius)
        .bg(c.bg)
        .border_1()
        .border_color(c.hairline)
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(logo)
}

/// Capsule-framed `Input::appearance(false)` on a `background` surface.
pub(super) fn capsule_input_bg(
    state: &Entity<InputState>,
    masked: bool,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let border = if state.focus_handle(cx).is_focused(window) {
        c.primary.opacity(0.65)
    } else {
        c.hairline
    };
    let input = Input::new(state)
        .appearance(false)
        .small()
        .disabled(disabled)
        .when(masked, Input::mask_toggle);
    h_flex()
        .w_full()
        .h(rems(2.0))
        .px_3()
        .items_center()
        .rounded_full()
        .bg(c.bg)
        .border_1()
        .border_color(border)
        .child(div().flex_1().min_w_0().child(input))
        .into_any_element()
}

/// Summary label for an auto-detected BIOS folder banner.
pub(super) fn detected_bios_label(det: &DetectedBiosFolder, max_systems: usize) -> SharedString {
    let sys_names: Vec<String> = det
        .systems
        .iter()
        .take(max_systems)
        .map(|id| systems::get(id).map_or_else(|| id.clone(), |s| s.short.clone()))
        .collect();
    t_args(
        "manage.emulators.bios.detected_found",
        &[("source", &det.label), ("systems", &sys_names.join(", "))],
    )
}

/// Spawn a periodic UI-repaint ticker while `ops` has running installs.
pub(super) fn spawn_ops_ticker<T: 'static>(
    ops: Entity<EngineOps>,
    window: &mut Window,
    cx: &mut Context<T>,
    on_stop: impl FnOnce(&mut T) + 'static,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor().timer(PROGRESS_TICK).await;
            let Ok(running) = this.update(cx, |_, cx| {
                cx.notify();
                !ops.read(cx).running.is_empty()
            }) else {
                return;
            };
            if !running {
                let _ = this.update(cx, |this, _| on_stop(this));
                return;
            }
        }
    })
}

/// Whether `choice` (engine and optional RetroArch core) is currently installed.
pub(super) fn choice_installed(choice: &EngineRef, statuses: &[EngineStatus]) -> bool {
    statuses
        .iter()
        .find(|s| s.manifest.id == choice.engine)
        .is_some_and(|st| {
            st.is_installed() && choice.core.as_deref().is_none_or(|c| st.has_core(c))
        })
}

/// Whether `choice` can be installed in one click given `st`, `host`, and Flatpak availability.
pub(super) fn can_install_choice(
    choice: &EngineRef,
    st: &EngineStatus,
    host: Host,
    has_fp: bool,
) -> bool {
    can_install_engine(&st.manifest, host, has_fp) || (choice.core.is_some() && st.is_installed())
}

/// Translucent semantic capsule pill tag (no stark solid fill).
pub(super) fn semantic_pill(label: impl Into<SharedString>, tone: Hsla, cx: &App) -> Div {
    pill_div(label.into(), PillTone::Custom(tone), None, false, cx)
}

/// Neutral hairline capsule qualifier tag.
pub(super) fn neutral_pill(label: impl Into<SharedString>, cx: &App) -> Div {
    pill_div(label.into(), PillTone::Neutral, None, false, cx)
}

/// Discrete capsule link button for cross-section shortcuts.
pub(super) fn discrete_link(
    id: &'static str,
    label: impl Into<SharedString>,
    trailing_icon: Option<IconName>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let link = cx.theme().link;
    let hover = hover_wash(cx);
    h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .keyboard_focusable(cx)
        .cursor_pointer()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .text_xs()
        .font_semibold()
        .text_color(link)
        .hover(move |s| s.bg(hover))
        .on_click(on_click)
        .child(label.into())
        .when_some(trailing_icon, |row, ic| {
            row.child(Icon::new(ic).xsmall().text_color(link))
        })
        .into_any_element()
}

/// Whether `manifest` can be installed in one click on `host`.
pub(crate) fn can_install_engine(manifest: &EngineManifest, host: Host, has_flatpak: bool) -> bool {
    manifest.installable_on(host, has_flatpak)
}

/// Only systems with games in the library raise missing-emulator or BIOS alerts.
pub(crate) fn system_needs_attention(game_count: usize, ready: bool, bios_warn: bool) -> bool {
    game_count > 0 && (!ready || bios_warn)
}

/// Parse a `#rrggbb` colour from `systems.json` into `Hsla`.
pub(super) fn parse_hex_color(hex: &str) -> Option<Hsla> {
    let hex = hex.strip_prefix('#')?;
    (hex.len() == 6).then(|| u32::from_str_radix(hex, 16).ok().map(|v| rgb(v).into()))?
}

pub(super) fn install_engine_target(id: String) -> InstallTarget {
    InstallTarget::Engine {
        id,
        release: None,
        make_default: true,
    }
}

/// Start a one-click install for `choice` (engine, RetroArch core, or both).
pub(super) fn install_choice(choice: &EngineRef, engine_installed: bool, cx: &mut App) {
    if !engine_installed {
        start_install(install_engine_target(choice.engine.clone()), cx);
    }
    if let Some(core) = choice.core.as_deref() {
        start_install(InstallTarget::Core { id: core.into() }, cx);
    }
}

pub(super) fn system_monogram(short: &str, fixed_width: bool, cx: &App) -> Div {
    let t = cx.theme();
    div()
        .when(fixed_width, |d| {
            d.w(rems(3.25)).py_0p5().flex().justify_center()
        })
        .when(!fixed_width, |d| d.px_2().py_1())
        .rounded(t.radius)
        .bg(t.background)
        .border_1()
        .border_color(hairline_color(cx))
        .text_xs()
        .font_bold()
        .flex_shrink_0()
        .child(short.to_string())
}

/// The display name of an engine choice: the engine, or "RetroArch · Core".
pub fn choice_name(choice: &EngineRef) -> String {
    let Some(m) = irori_engines::engine(&choice.engine) else {
        return choice.to_string();
    };
    match choice.core.as_deref() {
        Some(core) => format!("{} · {}", m.name, m.core(core).map_or(core, |c| &c.name)),
        None => m.name.clone(),
    }
}

pub(super) fn latest_update(
    releases_map: &HashMap<String, Vec<Release>>,
    status: &EngineStatus,
) -> Option<Release> {
    let newest = releases_map.get(&status.manifest.id)?.first()?.clone();
    status
        .tracked_version()
        .is_some_and(|have| {
            releases::compare_versions(&newest.version, have) == std::cmp::Ordering::Greater
        })
        .then_some(newest)
}

pub(super) fn channel_label(channel: ReleaseChannel) -> SharedString {
    match channel {
        ReleaseChannel::Stable => t("manage.emulators.channel.stable"),
        ReleaseChannel::Prerelease => t("manage.emulators.tag.channel_prerelease"),
        ReleaseChannel::Rolling => t("manage.emulators.tag.channel_rolling"),
    }
}

pub(super) fn engine_has_sha256(
    status: &EngineStatus,
    releases_map: &HashMap<String, Vec<Release>>,
) -> bool {
    releases_map
        .get(&status.manifest.id)
        .and_then(|l| l.first())
        .is_some_and(|r| r.sha256.is_some() || r.checksum_url.is_some())
        || status.manifest.sources.iter().any(|s| match s {
            irori_engines::manifest::Source::Github { checksums, .. }
            | irori_engines::manifest::Source::Gitlab { checksums, .. }
            | irori_engines::manifest::Source::Forgejo { checksums, .. } => checksums.is_some(),
            _ => false,
        })
}

pub(super) fn protection_tooltip(
    status: &EngineStatus,
    releases_map: &HashMap<String, Vec<Release>>,
    host: Host,
) -> Option<SharedString> {
    let extra = status
        .external_portable
        .as_ref()
        .map(|e| e.extra_preserve.as_slice())
        .unwrap_or(&[]);
    let paths = irori_engines::portable::protected_paths(&status.manifest, host.os, extra);
    let sha = engine_has_sha256(status, releases_map);
    if paths.is_empty() && !sha {
        return None;
    }
    let mut parts = Vec::new();
    if sha {
        parts.push(t("manage.emulators.tag.sha256").to_string());
    }
    if !paths.is_empty() {
        parts.push(
            t_args(
                "manage.emulators.catalog.preserves",
                &[("paths", &preview_names(&paths, 6))],
            )
            .to_string(),
        );
    }
    Some(parts.join(" · ").into())
}

pub(super) fn single_install_meta(status: &EngineStatus) -> Option<String> {
    let i = status.default_installation()?;
    Some(match i.origin {
        Origin::Managed => {
            let ver = t_args(
                "manage.emulators.origin.managed",
                &[("version", i.version.as_deref().unwrap_or("?"))],
            );
            let detail = match format::size(i.size) {
                Some(size) => t_args("manage.emulators.origin.managed_detail", &[("size", &size)]),
                None => t("manage.emulators.origin.managed_plain"),
            };
            format!("{ver} · {detail}")
        }
        Origin::ExternalPortable => match i.version.as_deref() {
            Some(ver) => format!(
                "{} · {}",
                t_args("manage.emulators.origin.managed", &[("version", ver)]),
                t("manage.emulators.origin.external_portable")
            ),
            None => t("manage.emulators.origin.external_portable").to_string(),
        },
        Origin::Flatpak => t("manage.emulators.origin.flatpak").to_string(),
        Origin::System | Origin::Windows => t("manage.emulators.origin.system").to_string(),
        Origin::App => t("manage.emulators.origin.app").to_string(),
        Origin::Custom => t("manage.emulators.origin.custom").to_string(),
    })
}

pub(super) fn preview_names(names: &[String], max: usize) -> String {
    let shown: Vec<&str> = names.iter().take(max).map(String::as_str).collect();
    let extra = names.len().saturating_sub(shown.len());
    if extra > 0 {
        format!("{} +{extra}", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

pub(super) fn cheevos_badge(engine_id: &str, cx: &App) -> AnyElement {
    let tip = t("manage.emulators.cheevos_tooltip");
    h_flex()
        .id(ElementId::Name(format!("cheevos-tip-{engine_id}").into()))
        .items_center()
        .justify_center()
        .size(rems(1.25))
        .rounded_full()
        .border_1()
        .border_color(hairline_color(cx))
        .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
        .child(
            Icon::new(IconName::Trophy)
                .xsmall()
                .text_color(UiColors::of(cx).muted),
        )
        .into_any_element()
}

pub(super) fn games_label(count: usize) -> SharedString {
    if count == 1 {
        t("manage.emulators.system.games_one")
    } else {
        t_args(
            "manage.emulators.system.games_other",
            &[("count", &count.to_string())],
        )
    }
}

fn bios_files(status: &SystemBios, state: FileState) -> String {
    status
        .files
        .iter()
        .filter(|f| f.state == state)
        .map(|f| match &f.region {
            Some(r) => format!("{} ({r})", f.name),
            None => f.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The BIOS line of a system: whether it is a warning, and its text.
/// `None` for systems that need no BIOS.
pub(crate) fn bios_line(status: &SystemBios) -> Option<(bool, SharedString)> {
    if status.files.is_empty() {
        return None;
    }
    Some(match status.state {
        SystemState::Ready => (false, t("manage.emulators.bios.ready")),
        SystemState::Unrecognized => (
            true,
            t_args(
                "manage.emulators.bios.unrecognized",
                &[("files", &bios_files(status, FileState::Unrecognized))],
            ),
        ),
        SystemState::Missing => (
            true,
            t_args(
                "manage.emulators.bios.missing",
                &[("files", &bios_files(status, FileState::Missing))],
            ),
        ),
        SystemState::Optional => (
            false,
            t_args(
                "manage.emulators.bios.optional",
                &[("files", &bios_files(status, FileState::Missing))],
            ),
        ),
    })
}

pub(super) fn render_op(live: &OpLive, cx: &App) -> Div {
    let progress = live.progress.unwrap_or_default();
    let unpacking = live.step.as_deref() == Some("Unpacking");
    let detail = if unpacking {
        t("manage.emulators.progress.unpacking").to_string()
    } else {
        [
            progress.percent.map(|p| {
                t_args(
                    "manage.emulators.progress.percent",
                    &[("percent", &format!("{p:.0}"))],
                )
                .to_string()
            }),
            Some(format::rate(progress.download_speed)).filter(|s| s != "—"),
            progress.eta_secs.filter(|e| *e > 0).map(|e| {
                t_args(
                    "manage.emulators.progress.time_left",
                    &[("time", &format::eta(Some(e)))],
                )
                .to_string()
            }),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    };
    v_flex()
        .w(rems(11.))
        .flex_shrink_0()
        .gap_1()
        .child(
            Progress::new("engine-progress")
                .value(progress.percent.unwrap_or(0.0))
                .loading(unpacking || progress.percent.is_none()),
        )
        .child(
            muted_xs(
                if detail.is_empty() {
                    t("manage.emulators.progress.starting").to_string()
                } else {
                    detail
                },
                cx,
            )
            .truncate(),
        )
}
