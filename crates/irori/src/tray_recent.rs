//! Keep the system tray's recent games list and rounded game icons synchronized
//! with both the library model and settings (including Viewer mode) across all
//! desktop OSes.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::App;
use irori_core::{GameId, Paths, Runner};
use irori_services::Backend;
use irori_ui::models::models;
use parking_lot::Mutex;

use crate::tray_icons::{TrayIconBitmap, render_game_icon, render_game_icon_bytes};
use crate::{AppHandles, tray};

/// Maximum number of recently played games shown directly at the top of the
/// system tray context menu.
pub(crate) const MAX_TRAY_RECENT: usize = 5;
const MAX_TRAY_TITLE_WORDS: usize = 5;
const MAX_TRAY_TITLE_CHARS: usize = 26;

/// Shorten long game titles for the system tray menu so a single verbose name
/// never stretches the context menu across the screen.
pub(crate) fn truncate_tray_title(title: &str) -> String {
    let words: Vec<&str> = title.split_whitespace().collect();
    if words.is_empty() {
        return String::new();
    }
    let normalized = words.join(" ");
    if words.len() <= MAX_TRAY_TITLE_WORDS && normalized.chars().count() <= MAX_TRAY_TITLE_CHARS {
        return normalized;
    }

    let mut out = String::new();
    for word in words.iter().take(MAX_TRAY_TITLE_WORDS) {
        let next_len = out.chars().count() + usize::from(!out.is_empty()) + word.chars().count();
        if !out.is_empty() && next_len > MAX_TRAY_TITLE_CHARS {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }

    // Handle a single very long token with no spaces.
    if out.chars().count() > MAX_TRAY_TITLE_CHARS {
        let keep = MAX_TRAY_TITLE_CHARS.saturating_sub(3);
        out = out.chars().take(keep).collect();
    }
    let trimmed = out
        .trim_end_matches([':', '-', ',', '/', ';', '|', '—', '–'])
        .trim_end();
    format!("{trimmed}...")
}

/// One recent game entry ready to display in the system tray menu.
#[derive(Clone, Debug)]
pub(crate) struct TrayGameEntry {
    pub(crate) id: GameId,
    pub(crate) title: String,
    pub(crate) icon: Option<TrayIconBitmap>,
}

/// Off-thread decoding input for one tray game entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrayGameSpec {
    pub(crate) id: GameId,
    pub(crate) title: String,
    pub(crate) art_candidates: Vec<PathBuf>,
    pub(crate) exe_fallback: Option<PathBuf>,
}

/// Recent game `(id, title)` pairs for the tray (empty while Viewer mode is on).
#[cfg(test)]
pub(crate) fn recent_games_for_tray(b: &Backend) -> Vec<(GameId, String)> {
    if b.settings.app().ui.viewer_mode {
        return Vec::new();
    }
    b.recent_games(true)
        .iter()
        .take(MAX_TRAY_RECENT)
        .map(|g| (g.id(), g.title.clone()))
        .collect()
}

/// Ordered, deduplicated local art candidates for a game's tray thumbnail.
fn art_candidates(game: &irori_core::GameInfo, paths: &Paths) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push_unique = |path: PathBuf| {
        if path.is_file() && !out.contains(&path) {
            out.push(path);
        }
    };
    push_unique(irori_extras::shortcuts::icon::icon_path_in(paths, game));
    push_unique(irori_extras::shortcuts::icon::exe_icon_path_in(paths, game));
    for src in [
        game.art_icon.as_deref(),
        game.program_icon.as_deref(),
        game.art_square.as_deref(),
        game.art_cover.as_deref(),
        game.art_wide.as_deref(),
        game.hero_art(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(path) = crate::export::local_art_path(src, paths) {
            push_unique(path);
        }
    }
    out
}

/// Recent game specs for off-thread thumbnail decoding.
pub(crate) fn recent_tray_specs(b: &Backend) -> Vec<TrayGameSpec> {
    if b.settings.app().ui.viewer_mode {
        return Vec::new();
    }
    let paths = Paths::get();
    b.recent_games(true)
        .iter()
        .take(MAX_TRAY_RECENT)
        .map(|g| TrayGameSpec {
            id: g.id(),
            title: g.title.clone(),
            art_candidates: art_candidates(g, paths),
            exe_fallback: irori_extras::shortcuts::icon::windows_program(g),
        })
        .collect()
}

/// Installed favorite game specs sorted alphabetically for the tray submenu
/// (empty while Viewer mode is on or when the user has no installed favorites).
pub(crate) fn favorite_tray_specs(b: &Backend) -> Vec<TrayGameSpec> {
    if b.settings.app().ui.viewer_mode {
        return Vec::new();
    }
    let paths = Paths::get();
    let lib = b.library();
    let user = b.userdata.snapshot();
    let mut games: Vec<Arc<irori_core::GameInfo>> = user
        .favourites
        .iter()
        .filter(|key| !user.hidden.contains(*key))
        .filter_map(|key| {
            let (runner, app) = key.split_once(':')?;
            lib.get(&GameId::new(Runner::from_id(runner)?, app))
                .cloned()
        })
        .filter(|g| g.is_installed)
        .collect();
    games.sort_by_key(|a| a.title.to_lowercase());
    games
        .into_iter()
        .map(|g| TrayGameSpec {
            id: g.id(),
            title: g.title.clone(),
            art_candidates: art_candidates(&g, paths),
            exe_fallback: irori_extras::shortcuts::icon::windows_program(&g),
        })
        .collect()
}

/// Recent and favorite game specs bundled for off-thread tray icon decoding.
pub(crate) fn tray_game_specs(b: &Backend) -> (Vec<TrayGameSpec>, Vec<TrayGameSpec>) {
    (recent_tray_specs(b), favorite_tray_specs(b))
}

/// Decode local game art off the UI thread into rounded 24x24 tray icons,
/// falling back to the game's own `.exe` icon when no local art decodes.
/// Reuses `cache` across entries so games appearing in both Recent and
/// Favorites never decode the same artwork file twice.
fn resolve_tray_entries_cached(
    specs: Vec<TrayGameSpec>,
    cache: &mut HashMap<PathBuf, Option<TrayIconBitmap>>,
) -> Vec<TrayGameEntry> {
    specs
        .into_iter()
        .map(|spec| {
            let icon = spec
                .art_candidates
                .iter()
                .find_map(|path| {
                    cache
                        .entry(path.clone())
                        .or_insert_with(|| render_game_icon(path))
                        .clone()
                })
                .or_else(|| {
                    spec.exe_fallback
                        .as_deref()
                        .and_then(irori_extras::shortcuts::pe_icon::icon_of)
                        .as_deref()
                        .and_then(render_game_icon_bytes)
                });
            TrayGameEntry {
                id: spec.id,
                title: spec.title,
                icon,
            }
        })
        .collect()
}

/// Resolve both recent and favorite tray game lists sharing one decode cache.
pub(crate) fn resolve_tray_pair(
    recent_specs: Vec<TrayGameSpec>,
    fav_specs: Vec<TrayGameSpec>,
) -> (Vec<TrayGameEntry>, Vec<TrayGameEntry>) {
    let mut cache = HashMap::new();
    (
        resolve_tray_entries_cached(recent_specs, &mut cache),
        resolve_tray_entries_cached(fav_specs, &mut cache),
    )
}

type TrayMenuKey = (Vec<TrayGameSpec>, Vec<TrayGameSpec>);

/// Deduplicate `specs` against `last` and decode tray icons only on change.
fn dedup_and_resolve(
    specs: TrayMenuKey,
    last: &Mutex<TrayMenuKey>,
) -> Option<(Vec<TrayGameEntry>, Vec<TrayGameEntry>)> {
    {
        let mut prev = last.lock();
        if *prev == specs {
            return None;
        }
        *prev = specs.clone();
    }
    let (recent_specs, fav_specs) = specs;
    Some(resolve_tray_pair(recent_specs, fav_specs))
}

/// Compute tray game specs and decode icons off the GPUI UI thread, returning
/// `None` when the specs are unchanged since `last`.
fn resolve_if_changed(
    b: &Backend,
    last: &Mutex<TrayMenuKey>,
) -> Option<(Vec<TrayGameEntry>, Vec<TrayGameEntry>)> {
    dedup_and_resolve(tray_game_specs(b), last)
}

/// Compute and decode the initial tray game entries off the GPUI UI thread
/// before updating the native Windows/macOS tray handle on the main thread.
#[cfg(not(target_os = "linux"))]
pub(crate) fn push_initial_tray_games(handle: tray::TrayHandle, cx: &mut App) {
    let b = irori_ui::backend(cx);
    let task = irori_ui::state::run_infallible(cx, async move {
        irori_core::task::spawn_blocking(move || {
            let (recent_specs, fav_specs) = tray_game_specs(&b);
            resolve_tray_pair(recent_specs, fav_specs)
        })
        .await
        .unwrap_or_default()
    });
    cx.spawn(async move |cx| {
        let Some((recent, favorites)) = task.await else {
            return;
        };
        cx.update(|_| tray::set_games(&handle, recent, favorites));
    })
    .detach();
}

/// Keep the tray's recent and favorite games in step with library and settings.
pub(crate) fn watch_recent_for_tray(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    let (library, settings) = (models(cx).library.clone(), models(cx).settings.clone());
    let last: Arc<Mutex<TrayMenuKey>> = Arc::new(Mutex::new(Default::default()));
    let push = std::rc::Rc::new(move |cx: &mut App| {
        let Some(h) = app.lock().tray.clone() else {
            return;
        };
        let b = irori_ui::backend(cx);
        let last = last.clone();
        #[cfg(target_os = "linux")]
        {
            let b_work = b.clone();
            b.spawn(async move {
                let resolved =
                    irori_core::task::spawn_blocking(move || resolve_if_changed(&b_work, &last))
                        .await
                        .ok()
                        .flatten();
                if let Some((recent, favorites)) = resolved {
                    tray::set_games(&h, recent, favorites).await;
                }
            });
        }
        #[cfg(not(target_os = "linux"))]
        {
            let task = irori_ui::state::run_infallible(cx, async move {
                irori_core::task::spawn_blocking(move || resolve_if_changed(&b, &last))
                    .await
                    .ok()
                    .flatten()
            });
            cx.spawn(async move |cx| {
                let Some(Some((recent, favorites))) = task.await else {
                    return;
                };
                cx.update(|_| tray::set_games(&h, recent, favorites));
            })
            .detach();
        }
    });
    push(cx);
    let on_library = push.clone();
    cx.observe(&library, move |_, cx| on_library(cx)).detach();
    cx.observe(&settings, move |_, cx| push(cx)).detach();
}

#[cfg(test)]
mod tests {
    use super::{TrayGameSpec, TrayMenuKey, dedup_and_resolve, truncate_tray_title};
    use irori_core::{GameId, Runner};
    use parking_lot::Mutex;

    #[test]
    fn dedup_and_resolve_skips_unchanged_specs_and_updates_on_change() {
        let last: Mutex<TrayMenuKey> = Mutex::new(Default::default());
        assert!(dedup_and_resolve((Vec::new(), Vec::new()), &last).is_none());

        let game = TrayGameSpec {
            id: GameId::new(Runner::Steam, "730"),
            title: "Counter-Strike 2".into(),
            art_candidates: Vec::new(),
            exe_fallback: None,
        };
        let first = dedup_and_resolve((vec![game.clone()], Vec::new()), &last)
            .expect("changed specs resolve");
        assert_eq!(first.0.len(), 1);
        assert_eq!(first.0[0].title, "Counter-Strike 2");
        assert!(first.1.is_empty());

        // Identical specs are skipped without re-resolving.
        assert!(dedup_and_resolve((vec![game], Vec::new()), &last).is_none());
    }

    #[test]
    fn tray_title_keeps_short_names_and_truncates_verbose_ones() {
        assert_eq!(truncate_tray_title("Dota 2"), "Dota 2");
        assert_eq!(truncate_tray_title("Diablo IV"), "Diablo IV");
        assert_eq!(
            truncate_tray_title("Bang-On Balls: Chronicles"),
            "Bang-On Balls: Chronicles"
        );
        assert_eq!(
            truncate_tray_title("The Walking Dead: The Telltale Definitive Series"),
            "The Walking Dead: The..."
        );
        assert_eq!(
            truncate_tray_title("FATAL FURY: City of the Wolves"),
            "FATAL FURY: City of the..."
        );
        assert_eq!(
            truncate_tray_title("One Two Three Four Five Six"),
            "One Two Three Four Five..."
        );
    }
}
