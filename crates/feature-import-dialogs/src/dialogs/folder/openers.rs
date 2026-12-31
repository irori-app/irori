//! Entry points for opening `AddFolderDialog` from a picked folder, a dropped
//! folder, or multiple dropped files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::{App, AppContext as _, Window};
use irori_core::GameId;
use irori_ui::i18n::t;

use super::super::{open_modal, pick_path};
use super::{AddFolderDialog, FolderDialogInput};

fn ensure_sideload_available(window: &mut Window, cx: &mut App) -> bool {
    if crate::sideload_store(cx).is_some() {
        return true;
    }
    irori_ui::toast::notify_error(
        t("library.folder.title"),
        &anyhow::anyhow!(t("library.sideload.error.unavailable").to_string()),
        window,
        cx,
    );
    false
}

/// Pick a folder, look for games in it and offer them.
pub fn open_add_folder_dialog(window: &mut Window, cx: &mut App) {
    open_platform_folder(None, window, cx);
}

/// Pick a folder with an optional target console hint and offer its games.
pub fn open_platform_folder(system: Option<String>, window: &mut Window, cx: &mut App) {
    if !ensure_sideload_available(window, cx) {
        return;
    }
    let pick = pick_path(true, t("library.folder.pick"), cx);
    window
        .spawn(cx, async move |cx| {
            let Some(folder) = pick.await else { return };
            if let Err(err) = cx.update(|window, cx| offer_folder(folder, system, window, cx)) {
                tracing::debug!("window closed before folder picker returned: {err:#}");
            }
        })
        .detach();
}

/// Look for games in a folder dropped on the library and offer them.
pub fn open_add_dropped_folder_dialog(folder: PathBuf, window: &mut Window, cx: &mut App) {
    open_rom_folder_dialog(folder, None, window, cx);
}

/// Validate dropped and manually chosen folders through the same entry point.
pub fn open_rom_folder_dialog(
    folder: PathBuf,
    system: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    if ensure_sideload_available(window, cx) {
        offer_folder(folder, system, window, cx);
    }
}

/// Look for games across multiple files or folders dropped on the library.
pub fn open_add_dropped_files_dialog(files: Vec<PathBuf>, window: &mut Window, cx: &mut App) {
    if !ensure_sideload_available(window, cx) || files.is_empty() {
        return;
    }
    let display_root = files
        .first()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .unwrap_or_default();
    window
        .spawn(cx, async move |cx| {
            let scan = cx.update(|_, cx| {
                let (files_bg, sideload, emulation) = (
                    files.clone(),
                    crate::sideload_store(cx),
                    crate::emulation_store(cx),
                );
                let scan = irori_ui::backend(cx).spawn_blocking(move || {
                    let mut pc = Vec::new();
                    if let Some(s) = sideload.as_ref() {
                        for p in &files_bg {
                            if p.is_dir() {
                                pc.extend(s.scan_folder(p));
                            } else if let Some(game) = s.game_of_file(p) {
                                pc.push(game);
                            }
                        }
                    }
                    let (roms, unrecognized) = emulation
                        .as_ref()
                        .map(|e| e.scan_files_preview_report_for_system(&files_bg, None))
                        .unwrap_or_default();
                    (pc, roms, unrecognized)
                });
                irori_ui::run(cx, async move { Ok(scan.await?) })
            });
            let Ok(scan) = scan else { return };
            let found = scan.await;
            if let Err(err) = cx.update(|window, cx| {
                let (found_pc, found_roms, unrecognized_roms) = match found {
                    Ok(found) => found,
                    Err(e) => {
                        irori_ui::toast::notify_error(t("library.folder.title"), &e, window, cx);
                        return;
                    }
                };
                let known = collect_known_paths(cx);
                let view = cx.new(|cx| {
                    AddFolderDialog::with_source(
                        FolderDialogInput {
                            folder: display_root.clone(),
                            dropped_files: Some(files.clone()),
                            found_pc,
                            found_roms,
                            unrecognized_roms,
                            known,
                            already_watched: true,
                        },
                        cx,
                    )
                });
                open_modal(t("library.folder.title"), 38.0, view, window, cx);
            }) {
                tracing::debug!("window closed before dropped-files scan finished: {err:#}");
            }
        })
        .detach();
}

fn collect_known_paths(cx: &App) -> HashMap<PathBuf, (GameId, Option<String>)> {
    let mut known: HashMap<PathBuf, (GameId, Option<String>)> = HashMap::new();
    let library = irori_ui::models(cx).library.read(cx);
    let overrides = &library.user.overrides;
    for g in library.snapshot.all_games() {
        if let Some(install) = g.install.as_ref()
            && !install.executable.is_empty()
        {
            let id = g.id();
            let cover = overrides
                .get(&id.key())
                .and_then(|o| o.art_cover.clone())
                .or_else(|| g.cover_art().map(str::to_string));
            known.insert(PathBuf::from(&install.executable), (id, cover));
        }
    }
    known
}

fn offer_folder(folder: PathBuf, system: Option<String>, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            let scan = cx.update(|_, cx| {
                let (folder, sideload, emulation) = (
                    folder.clone(),
                    crate::sideload_store(cx),
                    crate::emulation_store(cx),
                );
                let b = irori_ui::backend(cx);
                let hint = system.clone();
                let scan = b.spawn_blocking(move || {
                    let pc = sideload
                        .as_ref()
                        .map(|s| s.scan_folder(&folder))
                        .unwrap_or_default();
                    let (roms, unrecognized) = emulation
                        .as_ref()
                        .map(|e| e.preview_for_system(&folder, hint.as_deref()))
                        .unwrap_or_default();
                    (pc, roms, unrecognized)
                });
                irori_ui::run(cx, async move {
                    let (pc, roms, unknown) = scan.await?;
                    let plan = if roms.is_empty() {
                        Vec::new()
                    } else {
                        super::plan::inspect(&b, &roms).await
                    };
                    let connected = if plan.is_empty() {
                        false
                    } else {
                        let status = b.metadata.screenscraper_status().await;
                        status.configured && status.username.is_some()
                    };
                    Ok((pc, roms, unknown, plan, connected))
                })
            });
            let Ok(scan) = scan else { return };
            let found = scan.await;
            if let Err(err) = cx.update(|window, cx| {
                let (found_pc, found_roms, unrecognized_roms, plan, connected) = match found {
                    Ok(found) => found,
                    Err(e) => {
                        irori_ui::toast::notify_error(t("library.folder.title"), &e, window, cx);
                        return;
                    }
                };
                let known = collect_known_paths(cx);
                let already_watched = irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .rom_folders
                    .iter()
                    .any(|f| Path::new(f) == folder.as_path());
                let view = cx.new(|cx| {
                    let mut view = AddFolderDialog::new(
                        folder.clone(),
                        found_pc,
                        found_roms,
                        unrecognized_roms,
                        known,
                        already_watched,
                        cx,
                    );
                    view.plan = plan;
                    let app = &irori_ui::models(cx).settings.read(cx).app;
                    view.scrape = connected
                        && app.screenscraper.enabled
                        && app.screenscraper.auto_scrape_new_roms;
                    view.find_art = app.auto_fill_artwork || view.scrape;
                    view.expanded = !view.has_roms || view.rows.len() <= 1;
                    view.system = system.filter(|id| view.plan.iter().all(|p| &p.id == id));
                    view.watch_roms = view.can_watch_roms
                        && view
                            .rows
                            .iter()
                            .all(|r| matches!(r.item, super::ScannedItem::Rom(_)));
                    view
                });
                open_modal(t("library.folder.title"), 38.0, view, window, cx);
            }) {
                tracing::debug!("window closed before folder scan finished: {err:#}");
            }
        })
        .detach();
}
