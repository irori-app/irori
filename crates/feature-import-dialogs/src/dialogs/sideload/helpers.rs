//! Pure helper types, parsers, and shared UI builders for the add/edit sideload app dialog.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::InputState;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, SharedString, Window};
use irori_core::{GameId, GameMode, GameOverrides, Runner, cmd_spec::CancellationToken};
use irori_services::{Backend, InstallerFailure};
use irori_settings_schema::EnvVar;
use irori_ui::components::{HeroStatusCard, PillTone, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::sideload::{InstalledCandidate, PrefixSnapshot, SideloadPort};
use irori_ui::store_ports::sideload::{SideloadApp, SideloadPlatform};
use irori_ui::style::{TEXT_CONTRAST, legible};

pub(super) fn set_input(input: &Entity<InputState>, val: String, w: &mut Window, cx: &mut App) {
    input.update(cx, |s, cx| s.set_value(val, w, cx));
}

pub(super) fn cap_input(state: &Entity<InputState>, w: &Window, cx: &App) -> AnyElement {
    irori_ui::components::capsule_input(state, None, false, false, w, cx)
}

pub(super) fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

pub(super) fn hero_card(
    debug_id: &'static str,
    icon: IconName,
    tone: PillTone,
    title: SharedString,
    subtitle: SharedString,
) -> HeroStatusCard {
    let mut card = HeroStatusCard::new(icon, title);
    card.debug_id = Some(debug_id.into());
    card.tone = tone;
    card.subtitle = Some(subtitle);
    card
}

pub(super) fn danger_banner(id: &'static str, msg: SharedString, cx: &App) -> AnyElement {
    status_banner(
        ElementId::Name(id.into()),
        IconName::CircleAlert,
        PillTone::Danger,
        msg,
        None,
        cx,
    )
}

pub(super) fn game_overrides(b: &Backend, id: &GameId) -> Option<GameOverrides> {
    b.userdata.snapshot().overrides.get(&id.key()).cloned()
}

#[derive(Debug, Clone, Default)]
pub(super) struct PendingLinks {
    pub steam_link: Option<u32>,
    pub igdb_id: Option<u64>,
    pub gamedb_id: Option<u64>,
    pub launchbox_id: Option<u32>,
    pub lutris_slug: Option<String>,
    pub vndb_id: Option<String>,
}

pub(super) fn apply_pending_links(b: &Backend, id: &GameId, links: &PendingLinks) {
    if let Some(app_id) = links.steam_link {
        b.metadata.set_steam_link(id, Some(app_id.to_string()));
    }
    if let Some(igdb_id) = links.igdb_id {
        b.metadata.set_igdb_match(id, Some(igdb_id.to_string()));
    }
    if let Some(gamedb_id) = links.gamedb_id {
        b.metadata.set_gamedb_match(id, Some(gamedb_id.to_string()));
    }
    if let Some(lb_id) = links.launchbox_id {
        b.metadata.set_launchbox_match(id, Some(lb_id.to_string()));
    }
    if let Some(ref slug) = links.lutris_slug {
        b.metadata.set_lutris_match(id, Some(slug.clone()));
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArtUrlTarget {
    Cover,
    Background,
    Icon,
}

pub(super) const FIND_ONLINE_FLASH_DURATION: Duration = Duration::from_millis(1300);

pub(super) fn double_flash_strength(t: f32) -> f32 {
    (t.clamp(0.0, 1.0) * std::f32::consts::TAU).sin().powi(2)
}

/// Parse space- or newline-separated `KEY=VALUE` environment variable pairs.
pub(crate) fn parse_env_vars(raw: &str) -> Result<Vec<EnvVar>, SharedString> {
    let mut out: Vec<EnvVar> = Vec::new();
    for token in irori_core::cmd_spec::split_args(raw) {
        let Some((key, value)) = token.split_once('=').filter(|(k, _)| {
            !k.is_empty()
                && !k.starts_with(|c: char| c.is_ascii_digit())
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }) else {
            return Err(t_args(
                "library.sideload.error.invalid_env_var",
                &[("token", &token)],
            ));
        };
        out.retain(|e| e.key != key);
        out.push(EnvVar {
            key: key.into(),
            value: value.into(),
        });
    }
    Ok(out)
}

/// Format environment variables into a single editable line of `KEY=VALUE` pairs.
pub(crate) fn format_env_vars(vars: &[EnvVar]) -> String {
    vars.iter()
        .filter(|v| !v.key.trim().is_empty())
        .map(|v| {
            if v.value
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '"' | '\''))
            {
                let escaped = v.value.replace('\\', "\\\\").replace('"', "\\\"");
                format!("{}=\"{escaped}\"", v.key)
            } else {
                format!("{}={}", v.key, v.value)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Title suggested from an executable's file name, or from its parent folder for generic installers.
pub fn title_from_executable(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let raw = if matches!(
        stem.trim().to_ascii_lowercase().as_str(),
        "setup" | "install" | "installer" | "autorun"
    ) {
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
    let title = source
        .replace(['_', '.'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!title.is_empty()).then_some(title)
}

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

#[derive(Debug, Clone)]
pub(crate) struct InstallerRun {
    pub(crate) prefix: PathBuf,
    pub(crate) snapshot: Arc<PrefixSnapshot>,
    pub(crate) installer: PathBuf,
    pub(crate) extra_dir: Option<PathBuf>,
    pub(crate) log_file: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub(super) enum InstallerState {
    Idle,
    Starting,
    Running {
        run: InstallerRun,
        cancel: CancellationToken,
    },
    Picked {
        run: InstallerRun,
        picked: InstalledCandidate,
        alternatives: Vec<InstalledCandidate>,
    },
    Choose {
        run: InstallerRun,
        candidates: Vec<InstalledCandidate>,
    },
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveMode {
    Add,
    Finish(String),
    Edit(String),
}

pub fn save_mode(editing: Option<&str>, provisional: Option<&str>) -> SaveMode {
    match (editing, provisional) {
        (Some(name), _) => SaveMode::Edit(name.to_string()),
        (None, Some(name)) => SaveMode::Finish(name.to_string()),
        (None, None) => SaveMode::Add,
    }
}

/// Effective editable fields for [`super::SideloadDialog::with_app`].
pub(super) struct EffectiveSideloadFields {
    pub title: String,
    pub developer: Option<String>,
    pub genres: Vec<String>,
    pub cover: Option<String>,
    pub background: Option<String>,
    pub icon: Option<String>,
}

/// Resolve title, developer, genres, and artwork for `SideloadDialog`,
/// preferring active `UserData::overrides` when `editing` an existing app.
pub(super) fn effective_sideload_fields(
    editing: bool,
    existing: &SideloadApp,
    overrides: Option<&GameOverrides>,
) -> EffectiveSideloadFields {
    if !editing {
        return EffectiveSideloadFields {
            title: existing.title.clone(),
            developer: existing.developer.clone(),
            genres: existing.genres.clone(),
            cover: existing.cover_art.clone(),
            background: existing.background_art.clone(),
            icon: existing.icon_art.clone(),
        };
    }
    let (cover, background, icon) = effective_sideload_art(existing, overrides);
    EffectiveSideloadFields {
        title: effective_sideload_title(existing, overrides),
        developer: effective_sideload_developer(existing, overrides),
        genres: effective_sideload_genres(existing, overrides),
        cover,
        background,
        icon,
    }
}

/// Effective title when editing an existing sideloaded app (preferring an active
/// `GameOverrides::title` over `SideloadStore`'s stored title).
pub(super) fn effective_sideload_title(
    existing: &SideloadApp,
    overrides: Option<&GameOverrides>,
) -> String {
    overrides
        .and_then(|o| o.title.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| existing.title.clone())
}

/// Effective developer when editing an existing sideloaded app.
pub(super) fn effective_sideload_developer(
    existing: &SideloadApp,
    overrides: Option<&GameOverrides>,
) -> Option<String> {
    overrides
        .and_then(|o| o.developer.as_deref())
        .or(existing.developer.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Effective genres when editing an existing sideloaded app.
pub(super) fn effective_sideload_genres(
    existing: &SideloadApp,
    overrides: Option<&GameOverrides>,
) -> Vec<String> {
    overrides
        .and_then(|o| o.genres.as_ref())
        .cloned()
        .unwrap_or_else(|| existing.genres.clone())
}

/// Effective cover, background, and icon art when editing an existing sideloaded app.
pub(super) fn effective_sideload_art(
    existing: &SideloadApp,
    overrides: Option<&GameOverrides>,
) -> (Option<String>, Option<String>, Option<String>) {
    let pick = |ov: Option<&str>, base: Option<&str>| {
        [ov, base]
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|s| !s.is_empty())
            .map(str::to_string)
    };
    (
        pick(
            overrides.and_then(|o| o.art_cover.as_deref()),
            existing.cover_art.as_deref(),
        ),
        pick(
            overrides.and_then(|o| o.art_background.as_deref()),
            existing.background_art.as_deref(),
        ),
        pick(
            overrides.and_then(|o| o.art_icon.as_deref()),
            existing.icon_art.as_deref(),
        ),
    )
}

/// Reconcile `UserData::overrides` after saving a sideloaded app in "Edit app".
pub(super) fn sync_saved_sideload_overrides(
    overrides: &mut GameOverrides,
    modes: Option<Vec<GameMode>>,
    saved_art: (bool, bool, bool),
) -> bool {
    let mut changed = overrides.game_modes != modes;
    if changed {
        overrides.game_modes = modes;
    }
    changed |= overrides.title.take().is_some();
    changed |= overrides.art_cover.take().is_some();
    changed |= overrides.art_background.take().is_some();
    changed |= overrides.art_icon.take().is_some();
    let (has_cover, has_bg, has_icon) = saved_art;
    if has_cover {
        changed |= overrides
            .cleared_art
            .remove(&irori_core::ArtSlotKind::Cover);
    }
    if has_bg {
        changed |= overrides
            .cleared_art
            .remove(&irori_core::ArtSlotKind::Background);
    }
    if has_icon {
        changed |= overrides.cleared_art.remove(&irori_core::ArtSlotKind::Icon);
    }
    changed
}

pub(super) fn is_unlinked_synced(editing: bool, app: &SideloadApp) -> bool {
    editing
        && app.platform != SideloadPlatform::Browser
        && app.executable.is_none()
        && app.command.is_none()
        && app.launch_link.is_none()
        && app.flatpak_id.is_none()
        && app.ms_store_aumid.is_none()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PersistKind {
    Installed,
    Uninstalled,
    Synced,
}

pub(super) fn persist_kind(not_installed: bool, unlinked_synced: bool) -> PersistKind {
    if not_installed {
        PersistKind::Uninstalled
    } else if unlinked_synced {
        PersistKind::Synced
    } else {
        PersistKind::Installed
    }
}

pub(super) fn validate_for_kind(
    store: &dyn SideloadPort,
    kind: PersistKind,
    app: &SideloadApp,
) -> anyhow::Result<()> {
    match kind {
        PersistKind::Uninstalled => store.validate_uninstalled_app(app),
        PersistKind::Synced => store.validate_synced_app(app),
        PersistKind::Installed => store.validate_app(app),
    }
}

pub(super) async fn persist_app(
    store: &dyn SideloadPort,
    mode: SaveMode,
    kind: PersistKind,
    app: SideloadApp,
) -> anyhow::Result<GameId> {
    match (mode, kind) {
        (SaveMode::Edit(name) | SaveMode::Finish(name), PersistKind::Uninstalled) => {
            store.edit_uninstalled_app(&name, app).await?;
            Ok(GameId::new(Runner::Sideload, name.as_str()))
        }
        (SaveMode::Edit(name), PersistKind::Synced) => {
            store.edit_synced_app(&name, app).await?;
            Ok(GameId::new(Runner::Sideload, name.as_str()))
        }
        (SaveMode::Edit(name) | SaveMode::Finish(name), _) => {
            store.edit_app(&name, app).await?;
            Ok(GameId::new(Runner::Sideload, name.as_str()))
        }
        (SaveMode::Add, PersistKind::Uninstalled) => store.add_uninstalled_app(app).await,
        (SaveMode::Add, _) => store.add_app(app).await,
    }
}
