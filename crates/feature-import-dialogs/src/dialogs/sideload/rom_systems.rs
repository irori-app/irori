//! Emulated console system dropdown items and ROM/folder auto-detection.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::select::{SearchableVec, SelectItem, SelectState};
use gpui_kit::{App, Context, SharedString, Window};
use irori_engines::EngineManifest;
use irori_engines::manifest::Source;
use irori_ui::i18n::t;
use irori_ui::{Route, navigate};

use super::SideloadDialog;
use super::helpers::{apply_pending_links, game_overrides, set_input};
use crate::dialogs::{optional_text, text};

#[derive(Debug, Clone)]
pub(crate) struct RomSystemItem {
    pub(crate) id: String,
    pub(crate) title: SharedString,
}

impl SelectItem for RomSystemItem {
    type Value = String;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &String {
        &self.id
    }
}

pub(crate) type RomSystemSelect = SelectState<SearchableVec<RomSystemItem>>;

pub(crate) fn rom_system_items() -> SearchableVec<RomSystemItem> {
    let mut items: Vec<RomSystemItem> = irori_engines::systems::all()
        .iter()
        .map(|s| RomSystemItem {
            id: s.id.clone(),
            title: SharedString::from(if s.short.eq_ignore_ascii_case(&s.name) {
                s.name.clone()
            } else {
                format!("{} ({})", s.name, s.short)
            }),
        })
        .collect();
    irori_core::util::sort_by_key(&mut items, |i| i.title.to_lowercase());
    SearchableVec::new(items)
}

/// Result of inspecting a user-picked or dropped path for ROM/console hints.
#[derive(Debug, Clone, Copy)]
pub(super) enum RomPathMatch {
    /// Matched a specific console system by extension, header, or folder name.
    Detected(&'static irori_engines::System),
    /// Recognized as a console disc image or playlist (`.iso`, `.chd`, `.cue`,
    /// `.rvz`, `.cso`, etc.) whose exact console needs user confirmation.
    AmbiguousDisc,
    /// Not a ROM or console disc image.
    None,
}

/// Detect which emulated system a picked file or folder belongs to. Blocking; call off UI thread.
pub(super) fn detect_emulated_path(
    path: &Path,
    emulation: Option<&std::sync::Arc<dyn irori_ui::store_ports::emulation::EmulationPort>>,
) -> Option<&'static irori_engines::System> {
    irori_engines::systems::detect_picked_path(path, |dir| {
        emulation.is_some_and(|e| e.has_dos_program(dir))
    })
}

/// Like [`detect_emulated_path`], also identifying ambiguous console disc
/// images so `SideloadDialog` switches to Emulator mode automatically instead
/// of leaving them as host executables.
pub(super) fn detect_emulated_path_or_disc(
    path: &Path,
    emulation: Option<&std::sync::Arc<dyn irori_ui::store_ports::emulation::EmulationPort>>,
) -> RomPathMatch {
    if let Some(sys) = detect_emulated_path(path, emulation) {
        return RomPathMatch::Detected(sys);
    }
    if irori_engines::systems::is_console_disc_extension(path) {
        return RomPathMatch::AmbiguousDisc;
    }
    RomPathMatch::None
}

fn wildcard_matches_ci(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_ascii_lowercase(), name.to_ascii_lowercase());
    match p.split_once('*') {
        Some((pre, post)) => {
            n.len() >= pre.len() + post.len() && n.starts_with(pre) && n.ends_with(post)
        }
        None => p == n,
    }
}

fn manifest_matches_executable(
    manifest: &EngineManifest,
    file_name: &str,
    stem: &str,
    ext: Option<&str>,
) -> bool {
    if manifest.custom {
        return false;
    }
    if manifest
        .binaries
        .windows
        .iter()
        .chain(&manifest.binaries.linux)
        .chain(&manifest.binaries.macos)
        .any(|pat| wildcard_matches_ci(pat, file_name))
    {
        return true;
    }
    manifest.sources.iter().any(|source| match source {
        Source::Windows { paths } => paths.iter().any(|p| {
            p.rsplit(['\\', '/'])
                .next()
                .is_some_and(|n| n.eq_ignore_ascii_case(file_name))
        }),
        Source::MacApp { bundle } => bundle.eq_ignore_ascii_case(file_name),
        Source::Path { names } => {
            let cand = match ext {
                Some("exe") => Some(stem),
                None => Some(file_name),
                _ => None,
            };
            cand.is_some_and(|c| names.iter().any(|n| n.eq_ignore_ascii_case(c)))
        }
        _ => false,
    })
}

/// Detect whether `path` looks like a known emulator executable (pure in-memory filename match).
pub(super) fn detect_emulator_executable(
    path: &Path,
    preferred_system: Option<&str>,
) -> Option<Arc<EngineManifest>> {
    let file_name = path
        .file_name()?
        .to_str()?
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()?
        .trim();
    if file_name.is_empty() {
        return None;
    }
    let name_path = Path::new(file_name);
    let ext = name_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !matches!(ext.as_deref(), None | Some("exe" | "appimage" | "app")) {
        return None;
    }
    let stem = name_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let mut fallback: Option<Arc<EngineManifest>> = None;
    for manifest in irori_engines::engines().iter() {
        if !manifest_matches_executable(manifest, file_name, stem, ext.as_deref()) {
            continue;
        }
        if preferred_system.is_some_and(|sys| manifest.systems.iter().any(|s| s == sys)) {
            return Some(manifest.clone());
        }
        fallback.get_or_insert_with(|| manifest.clone());
    }
    fallback
}

impl SideloadDialog {
    pub(super) fn selected_rom_system(&self, cx: &App) -> Option<String> {
        self.rom_system_select.read(cx).selected_value().cloned()
    }

    pub(super) fn schedule_rom_detection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some()
            || self.s.replaces.is_some()
            || crate::emulation_store(cx).is_none()
        {
            return;
        }
        let raw = text(&self.executable, cx);
        if raw.is_empty() {
            self.s._detect_rom_task = None;
            return;
        }
        let path = PathBuf::from(&raw);
        let emulation = crate::emulation_store(cx);
        let task = cx
            .background_executor()
            .spawn(async move { detect_emulated_path_or_disc(&path, emulation.as_ref()) });
        self.s._detect_rom_task = Some(cx.spawn_in(window, async move |this, cx| {
            let matched = task.await;
            if let Err(err) = this.update_in(cx, |this, w, cx| {
                if text(&this.executable, cx) != raw {
                    return;
                }
                let mut changed = false;
                let mut rematch = false;
                match matched {
                    RomPathMatch::Detected(sys) => {
                        let id = sys.id.clone();
                        this.rom_system_select
                            .update(cx, |s, cx| s.set_selected_value(&id, w, cx));
                        if !this.s.emulated {
                            (this.s.emulated, this.s.rom_auto_switched) =
                                (true, Some(sys.name.clone().into()));
                        }
                        (changed, rematch) = (true, true);
                    }
                    RomPathMatch::AmbiguousDisc if !this.s.emulated => {
                        (this.s.emulated, changed, rematch) = (true, true, true);
                    }
                    _ => {}
                }
                if !matches!(matched, RomPathMatch::None) || this.s.emulated {
                    let path_ref = Path::new(&raw);
                    let cur = text(&this.title, cx);
                    let raw_title =
                        super::helpers::title_from_executable(path_ref).unwrap_or_default();
                    if (cur.is_empty() || cur == raw_title)
                        && let Some(stem) = path_ref.file_stem().and_then(|s| s.to_str())
                    {
                        let clean = crate::emulation_store(cx)
                            .map(|e| e.parse_rom_title(stem))
                            .unwrap_or_else(|| stem.to_string());
                        if !clean.is_empty() && clean != cur {
                            set_input(&this.title, clean, w, cx);
                            (changed, rematch) = (true, true);
                        }
                    }
                }
                if rematch {
                    this.s.auto_match_query.clear();
                    this.schedule_auto_match(w, cx);
                }
                if changed {
                    cx.notify();
                }
            }) {
                tracing::debug!("sideload dialog closed before ROM detection finished: {err:#}");
            }
        }));
    }

    pub(super) fn add_as_rom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = crate::emulation_store(cx) else {
            return;
        };
        let raw = text(&self.executable, cx);
        if raw.is_empty() {
            return self.set_error(t("library.sideload.hint.enter_rom"), cx);
        }
        let (path, system, title) = (
            PathBuf::from(raw),
            self.selected_rom_system(cx),
            optional_text(&self.title, cx),
        );
        let (cover, square, wide, bg, logo, icon, dev) = (
            optional_text(&self.cover, cx),
            self.s.pending_square.clone(),
            self.s.pending_wide.clone(),
            optional_text(&self.background, cx),
            self.s.pending_logo.clone(),
            optional_text(&self.icon, cx),
            optional_text(&self.developer, cx),
        );
        let genres: Vec<String> = text(&self.genres, cx)
            .split(',')
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_owned)
            .collect();
        let mut pending_extra = self.collect_pending_extra(cx);
        let desc = self.description.read(cx).value().trim().to_owned();
        if !desc.is_empty() {
            pending_extra.description = Some(desc);
        }
        if let Some(rd) = optional_text(&self.release_date, cx) {
            pending_extra.release_date = Some(rd);
        }
        let (pending_links, b) = (self.s.pending_links.clone(), irori_ui::backend(cx));
        (self.s.saving, self.error) = (true, None);
        cx.notify();
        let task = irori_ui::run(cx, async move {
            let id = store.add_game(&path, system.as_deref(), title).await?;
            if cover.is_some()
                || square.is_some()
                || wide.is_some()
                || bg.is_some()
                || logo.is_some()
                || icon.is_some()
                || dev.is_some()
                || !genres.is_empty()
            {
                let mut o = game_overrides(&b, &id).unwrap_or_default();
                (
                    o.art_cover,
                    o.art_square,
                    o.art_wide,
                    o.art_background,
                    o.art_logo,
                    o.art_icon,
                    o.developer,
                ) = (
                    cover.or(o.art_cover),
                    square.or(o.art_square),
                    wide.or(o.art_wide),
                    bg.or(o.art_background),
                    logo.or(o.art_logo),
                    icon.or(o.art_icon),
                    dev.or(o.developer),
                );
                if !genres.is_empty() {
                    o.genres = Some(genres);
                }
                b.userdata.set_overrides(&id, o);
            }
            apply_pending_links(&b, &id, &pending_links);
            if pending_extra != irori_services::FetchedApply::default() {
                b.metadata.apply_fetched_metadata(&id, pending_extra).await;
            }
            if b.settings.app().auto_fill_artwork {
                b.metadata.start_artwork_fill(
                    vec![id.clone()],
                    irori_services::ArtworkFillKind::AutoNewGames,
                    false,
                );
            }
            Ok(id)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, w, cx| {
                this.s.saving = false;
                match result {
                    Ok(id) => {
                        this.discard_provisional(cx);
                        w.close_dialog(cx);
                        navigate(Route::Game(id), cx);
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            }) {
                tracing::debug!("sideload dialog closed before ROM save finished: {err:#}");
            }
        })
        .detach();
    }
}
