//! Pure helper types and parsers for the add/edit sideload app dialog.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla, SharedString};
use irori_core::process::CancellationToken;
use irori_core::{EnvVar, GameMode, GameOverrides};
use irori_services::InstallerFailure;
use irori_sideload::scan::{InstalledCandidate, PrefixSnapshot};
use irori_sideload::{SideloadApp, SideloadPlatform};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};

/// Name of an app type choice.
pub(super) fn platform_label(platform: SideloadPlatform) -> SharedString {
    match platform {
        SideloadPlatform::Windows => t("library.sideload.platform.pc_windows"),
        SideloadPlatform::Linux => t("library.sideload.platform.pc_linux"),
        SideloadPlatform::Mac => t("library.sideload.platform.pc_mac"),
        SideloadPlatform::Browser => t("library.sideload.platform.web"),
    }
}

pub(super) fn platform_icon(platform: SideloadPlatform) -> IconName {
    match platform {
        SideloadPlatform::Browser => IconName::Globe,
        SideloadPlatform::Linux => IconName::SquareTerminal,
        SideloadPlatform::Windows | SideloadPlatform::Mac => IconName::AppWindow,
    }
}

pub(super) fn env_placeholder(platform: SideloadPlatform) -> SharedString {
    if platform == SideloadPlatform::Windows {
        t("library.sideload.placeholder.env_vars_windows")
    } else {
        t("library.sideload.placeholder.env_vars_native")
    }
}

pub(super) fn active_accent(cx: &App) -> Hsla {
    let theme = cx.theme();
    legible(theme.primary, &[theme.background], TEXT_CONTRAST, cx)
}

/// Which artwork slot currently has its inline URL/path input open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArtUrlTarget {
    Cover,
    Background,
    Icon,
}

pub(super) const FIND_ONLINE_FLASH_DURATION: Duration = Duration::from_millis(1300);

/// Smooth two-pulse curve in `0.0..=1.0` (peaks at `0.25` and `0.75`, `0.0` at `1.0`).
pub(super) fn double_flash_strength(t: f32) -> f32 {
    (t.clamp(0.0, 1.0) * std::f32::consts::TAU).sin().powi(2)
}

/// Parse space- or newline-separated `KEY=VALUE` environment variable pairs.
pub(crate) fn parse_env_vars(raw: &str) -> Result<Vec<EnvVar>, SharedString> {
    let mut out: Vec<EnvVar> = Vec::new();
    for token in irori_core::process::split_args(raw) {
        let Some((key, value)) = token.split_once('=') else {
            return Err(t_args(
                "library.sideload.error.invalid_env_var",
                &[("token", &token)],
            ));
        };
        let valid_key = !key.is_empty()
            && !key.starts_with(|c: char| c.is_ascii_digit())
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid_key {
            return Err(t_args(
                "library.sideload.error.invalid_env_var",
                &[("token", &token)],
            ));
        }
        out.retain(|existing| existing.key != key);
        out.push(EnvVar {
            key: key.to_string(),
            value: value.to_string(),
        });
    }
    Ok(out)
}

/// Format environment variables into a single editable line of `KEY=VALUE` pairs.
pub(crate) fn format_env_vars(vars: &[EnvVar]) -> String {
    vars.iter()
        .filter(|v| !v.key.trim().is_empty())
        .map(|v| {
            let needs_quotes = v.value.chars().any(char::is_whitespace)
                || v.value.contains('"')
                || v.value.contains('\'');
            if needs_quotes {
                let escaped = v.value.replace('\\', "\\\\").replace('"', "\\\"");
                format!("{}=\"{escaped}\"", v.key)
            } else {
                format!("{}={}", v.key, v.value)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Title suggested from an executable's file name (`/x/Hollow_Knight.exe` →
/// `Hollow Knight`), or from its parent folder when the executable has a
/// generic installer name (`/x/Void Reaver [FitGirl Repack]/setup.exe` →
/// `Void Reaver`).
pub fn title_from_executable(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let lower = stem.trim().to_ascii_lowercase();
    let generic = matches!(
        lower.as_str(),
        "setup" | "install" | "installer" | "autorun"
    );
    let raw = if generic {
        path.parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(stem)
    } else {
        stem
    };
    let stripped = strip_bracket_tags(raw);
    let source = if stripped.trim().is_empty() {
        raw
    } else {
        &stripped
    };
    let title = source.replace(['_', '.'], " ");
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then_some(title)
}

/// Remove `[FitGirl Repack]`-style bracketed tags from a folder name.
pub(super) fn strip_bracket_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for ch in s.chars() {
        match ch {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Prefix and baseline snapshot for an installer started from this dialog.
#[derive(Debug, Clone)]
pub(crate) struct InstallerRun {
    pub(crate) prefix: PathBuf,
    pub(crate) snapshot: Arc<PrefixSnapshot>,
    pub(crate) installer: PathBuf,
    pub(crate) extra_dir: Option<PathBuf>,
    pub(crate) log_file: Option<PathBuf>,
}

/// Progress of "Run installer…".
#[derive(Debug, Clone)]
pub(super) enum InstallerState {
    Idle,
    /// Preparing the prefix and starting the setup program.
    Starting,
    /// The installer is running; Irori waits for it to exit and then scans.
    Running {
        run: InstallerRun,
        cancel: CancellationToken,
    },
    /// One executable was auto-filled (or chosen by the user from a list).
    Picked {
        run: InstallerRun,
        picked: InstalledCandidate,
        alternatives: Vec<InstalledCandidate>,
    },
    /// Multiple executables were found; ask the user to choose one.
    Choose {
        run: InstallerRun,
        candidates: Vec<InstalledCandidate>,
    },
    /// No executable was detected; show either the failure alert or manual
    /// Browse guidance alongside recovery actions.
    Manual {
        run: InstallerRun,
        exit_error: Option<InstallerFailure>,
    },
}

impl InstallerState {
    pub(super) fn is_busy(&self) -> bool {
        matches!(self, Self::Starting | Self::Running { .. })
    }
}

/// How saving the form applies to the sideload store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveMode {
    /// Add a new app.
    Add,
    /// Turn the entry created for an installer into the new app.
    Finish(String),
    /// Change an existing app.
    Edit(String),
}

/// Pick the save mode from the dialog's state.
pub fn save_mode(editing: Option<&str>, provisional: Option<&str>) -> SaveMode {
    match (editing, provisional) {
        (Some(name), _) => SaveMode::Edit(name.to_string()),
        (None, Some(name)) => SaveMode::Finish(name.to_string()),
        (None, None) => SaveMode::Add,
    }
}

/// Effective cover, background, and icon art when editing an existing sideloaded
/// app: per-game overrides (written by Game Settings) take precedence over the
/// values stored in `SideloadStore`.
pub(super) fn effective_sideload_art(
    existing: &SideloadApp,
    overrides: Option<&GameOverrides>,
) -> (Option<String>, Option<String>, Option<String>) {
    let non_empty = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let cover = overrides
        .and_then(|o| non_empty(o.art_cover.as_deref()))
        .or_else(|| non_empty(existing.cover_art.as_deref()));
    let background = overrides
        .and_then(|o| non_empty(o.art_background.as_deref()))
        .or_else(|| non_empty(existing.background_art.as_deref()));
    let icon = overrides
        .and_then(|o| non_empty(o.art_icon.as_deref()))
        .or_else(|| non_empty(existing.icon_art.as_deref()));
    (cover, background, icon)
}

/// Reconcile `UserData::overrides` after saving a sideloaded app in "Edit app":
/// apply `modes` and clear `art_cover`, `art_background`, and `art_icon` so the
/// freshly saved `SideloadStore` artwork takes effect immediately without being
/// shadowed by stale overrides. Keeps unrelated overrides (`art_wide`,
/// `art_logo`, etc.) intact. Returns `true` if `overrides` changed.
/// Circular tinted icon halo used in Add game collapsible/sandbox cards.
pub(super) fn icon_halo(
    icon: IconName,
    tint: gpui_kit::Hsla,
    cx: &gpui_kit::App,
) -> gpui_kit::AnyElement {
    use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
    use gpui_kit::{IntoElement as _, ParentElement as _, Styled as _, div, px};
    let theme = cx.theme();
    let color = irori_ui::style::legible(
        tint,
        &[theme.background, theme.secondary],
        irori_ui::style::ICON_CONTRAST,
        cx,
    );
    div()
        .flex_shrink_0()
        .w(px(26.))
        .h(px(26.))
        .rounded_full()
        .bg(tint.opacity(0.16))
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).xsmall().text_color(color))
        .into_any_element()
}

pub(super) fn sync_saved_sideload_overrides(
    overrides: &mut GameOverrides,
    modes: Option<Vec<GameMode>>,
) -> bool {
    let mut changed = false;
    if overrides.game_modes != modes {
        overrides.game_modes = modes;
        changed = true;
    }
    if overrides.art_cover.take().is_some() {
        changed = true;
    }
    if overrides.art_background.take().is_some() {
        changed = true;
    }
    if overrides.art_icon.take().is_some() {
        changed = true;
    }
    changed
}
