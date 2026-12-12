//! Shared UI primitives, status helpers, and catalog constants for the
//! Emulators page and its focused dialogs.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Rems, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, rems, rgb,
};
use irori_engines::bios::{FileState, SystemBios, SystemState};
use irori_engines::releases::{self, Release};
use irori_engines::{EngineManifest, EngineRef, Host, Origin};
use irori_services::EngineStatus;
use irori_ui::components::SystemLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{
    ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible, visible_size,
};
use irori_ui::surface::{hairline_color, hover_wash};

use super::ops::{InstallTarget, OpLive, start_install};
use crate::common::{PILL, info_tip, plain_tooltip};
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

/// Clamp a dialog's target rem width to the visible window bounds (subtracting
/// Linux CSD margins via [`visible_size`]) so modals never overflow Steam Deck.
pub(super) fn dialog_width(target_rem: f32, window: &Window) -> Pixels {
    let rem = window.rem_size();
    (rem * target_rem).min((visible_size(window).width - rem * 4.).max(rem * 20.))
}

/// Clamp a scrollable dialog body's target rem height against the visible
/// window height (minus dialog header/footer/padding `chrome_rem`) so modals
/// fit compact `800x540` and Steam Deck `1280x800` viewports without clipping.
pub(super) fn dialog_scroll_height(target_rem: f32, chrome_rem: f32, window: &Window) -> Pixels {
    let rem = window.rem_size();
    let available = (visible_size(window).height - rem * chrome_rem).max(rem * 8.);
    (rem * target_rem).min(available)
}

/// Keep `max_h` outside `overflow_y_scrollbar()`: `gpui-component`'s
/// `Scrollable` copies `max_size` onto its outer wrapper while keeping it on
/// the inner content element, which otherwise caps content height to the
/// viewport and disables vertical scrolling.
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

/// Standardized dialog title row with a tinted circular icon halo and an
/// optional `(i)` info tooltip (matches Settings confirmation dialogs).
pub(super) fn dialog_title(
    icon: IconName,
    tone: Hsla,
    title: impl Into<SharedString>,
    tip: Option<(&'static str, SharedString)>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let fg = legible(tone, &[theme.popover, theme.secondary], ICON_CONTRAST, cx);
    h_flex()
        .items_center()
        .gap_2p5()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .size(rems(1.9))
                .rounded_full()
                .bg(tone.opacity(0.14))
                .border_1()
                .border_color(tone.opacity(0.35))
                .child(Icon::new(icon).small().text_color(fg)),
        )
        .child(div().min_w_0().truncate().child(title.into()))
        .when_some(tip, |row, (key, text)| row.child(info_tip(key, text, cx)))
}

/// Styled destructive confirmation dialog with a circular danger icon halo and
/// capsule footer buttons (matches Global Settings confirmation modals).
pub(super) fn confirm_danger_dialog(
    id_prefix: &'static str,
    title: SharedString,
    description: SharedString,
    confirm_label: SharedString,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_confirm = Rc::new(on_confirm);
    let width = dialog_width(28., window);
    window.open_dialog(cx, move |dialog, _, cx| {
        let theme = cx.theme();
        let danger = theme.danger;
        let muted = theme.muted_foreground;
        let on_confirm = on_confirm.clone();
        let title_el = dialog_title(IconName::Trash, danger, title.clone(), None, cx);
        let cancel_id = ElementId::Name(format!("{id_prefix}-cancel").into());
        let confirm_id = ElementId::Name(format!("{id_prefix}-confirm").into());
        dialog
            .title(title_el)
            .width(width)
            .child(div().text_sm().text_color(muted).child(description.clone()))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new(cancel_id)
                            .ghost()
                            .rounded(PILL)
                            .label(t("manage.emulators.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new(confirm_id)
                            .danger()
                            .rounded(PILL)
                            .icon(IconName::Trash)
                            .label(confirm_label.clone())
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let cb = on_confirm.clone();
                                window.defer(cx, move |window, cx| cb(window, cx));
                            }),
                    ),
            )
    });
}

/// Translucent semantic capsule pill tag (no stark solid fill).
pub(super) fn semantic_pill(label: impl Into<SharedString>, tone: Hsla, cx: &App) -> Tag {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.secondary, theme.background],
        TEXT_CONTRAST,
        cx,
    );
    Tag::custom(tone.opacity(0.14), fg, tone.opacity(0.35))
        .xsmall()
        .rounded_full()
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(label.into())
}

/// Neutral hairline capsule qualifier tag.
pub(super) fn neutral_pill(label: impl Into<SharedString>, cx: &App) -> Tag {
    let theme = cx.theme();
    Tag::custom(theme.background, theme.muted_foreground, hairline_color(cx))
        .xsmall()
        .rounded_full()
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(label.into())
}

/// Discrete capsule link button for cross-section shortcuts (e.g. `LaunchBox`
/// in `Advanced -> Artwork`, or RetroAchievements notices in `General -> Integrations`).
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
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(rgb(value).into())
}

pub(super) fn muted_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub(super) fn row_between() -> Div {
    h_flex()
        .w_full()
        .gap_3()
        .flex_wrap()
        .items_center()
        .justify_between()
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
        start_install(
            InstallTarget::Core {
                id: core.to_string(),
            },
            cx,
        );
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
        Some(core) => format!(
            "{} · {}",
            m.name,
            m.core(core).map_or(core, |c| c.name.as_str())
        ),
        None => m.name.clone(),
    }
}

pub(super) fn latest_update(
    releases_map: &HashMap<String, Vec<Release>>,
    status: &EngineStatus,
) -> Option<Release> {
    let newest = releases_map.get(&status.manifest.id)?.first()?.clone();
    status
        .newest_managed()
        .is_some_and(|have| {
            releases::compare_versions(&newest.version, have) == std::cmp::Ordering::Greater
        })
        .then_some(newest)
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
    div()
        .id(ElementId::Name(format!("cheevos-tip-{engine_id}").into()))
        .flex()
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
                .text_color(cx.theme().muted_foreground),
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

fn bios_files(status: &SystemBios, state: FileState) -> Vec<String> {
    status
        .files
        .iter()
        .filter(|f| f.state == state)
        .map(|f| match &f.region {
            Some(r) => format!("{} ({r})", f.name),
            None => f.name.clone(),
        })
        .collect()
}

/// The BIOS line of a system: whether it is a warning, and its text.
/// `None` for systems that need no BIOS.
pub(crate) fn bios_line(status: &SystemBios) -> Option<(bool, SharedString)> {
    if status.files.is_empty() {
        return None;
    }
    let names = |state: FileState| bios_files(status, state).join(", ");
    Some(match status.state {
        SystemState::Ready => (false, t("manage.emulators.bios.ready")),
        SystemState::Unrecognized => (
            true,
            t_args(
                "manage.emulators.bios.unrecognized",
                &[("files", &names(FileState::Unrecognized))],
            ),
        ),
        SystemState::Missing => (
            true,
            t_args(
                "manage.emulators.bios.missing",
                &[("files", &names(FileState::Missing))],
            ),
        ),
        SystemState::Optional => (
            false,
            t_args(
                "manage.emulators.bios.optional",
                &[("files", &names(FileState::Missing))],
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
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .truncate()
                .child(if detail.is_empty() {
                    t("manage.emulators.progress.starting").to_string()
                } else {
                    detail
                }),
        )
}

pub(super) fn custom_definition(
    status: &EngineStatus,
) -> (String, irori_engines::custom::CustomEngine) {
    let m = &status.manifest;
    let program = status
        .installations
        .iter()
        .find(|i| i.origin == Origin::Custom)
        .map(|i| i.program.clone())
        .unwrap_or_default();
    (
        m.id.clone(),
        irori_engines::custom::CustomEngine {
            name: m.name.clone(),
            program,
            args: irori_engines::custom::args_line(&m.launch.args),
            systems: m.systems.clone(),
        },
    )
}

pub(super) fn not_downloadable_text(m: &EngineManifest, host: Host) -> SharedString {
    let found_elsewhere = m.sources.iter().any(|s| !s.is_managed());
    let hosts = match irori_engines::EngineUnavailable::no_build(m, host).map(|e| e.reason) {
        Some(irori_engines::Unavailable::NoBuild { hosts }) => hosts,
        _ => Vec::new(),
    };
    if found_elsewhere || hosts.is_empty() {
        return t("manage.emulators.not_downloadable");
    }
    let hosts: Vec<String> = hosts
        .iter()
        .map(|h| irori_engines::host::label(h))
        .collect();
    t_args(
        "manage.emulators.no_build",
        &[("engine", &m.name), ("hosts", &hosts.join(", "))],
    )
}
