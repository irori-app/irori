//! Importing installed games from the official itch desktop app (`butler.db`).
//!
//! Reads itch's local `butler.db` strictly read-only via [`irori_itch::itch_app_import`],
//! adopts runnable caves natively into `ItchStore` (`Runner::Itch`, falling back
//! to `SideloadStore` if the itch store is unavailable), merges playtime and
//! last-played dates without double counting, and records itch's cave folders
//! in `irori_core_io::fs_guard::OtherLaunchers` so Irori never deletes files
//! managed by the official itch app.

#[cfg(feature = "store-itch")]
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_services::Backend;
use irori_sideload::SideloadStore;
use irori_ui::hooks::LutrisSummary;

#[cfg(feature = "store-itch")]
pub type ItchStoreRef = irori_itch::ItchStore;
#[cfg(not(feature = "store-itch"))]
pub struct ItchStoreRef;

#[cfg(feature = "store-itch")]
const LAUNCHER: &str = "itch";

/// Import every official itch desktop app installation found on this computer.
#[cfg(feature = "store-itch")]
pub async fn import(
    backend: &Backend,
    itch: Option<Arc<ItchStoreRef>>,
    sideload: Option<Arc<SideloadStore>>,
) -> Result<LutrisSummary> {
    use anyhow::Context as _;
    use irori_core_io::itch_app::ItchAppDirs;
    use irori_itch::itch_app_import;

    let custom = backend.settings.app().launcher_paths.itch_path();
    let installs =
        irori_core::task::spawn_blocking(move || ItchAppDirs::discover_with(custom.as_deref()))
            .await
            .context("looking for the itch app stopped")?;
    anyhow::ensure!(
        !installs.is_empty(),
        "No itch app library was found on this computer"
    );
    let mut plans = Vec::with_capacity(installs.len());
    for dirs in installs {
        plans.push(itch_app_import::plan_async(dirs).await?);
    }
    apply_plans(backend, plans, itch.as_deref(), sideload.as_deref()).await
}

#[cfg(not(feature = "store-itch"))]
pub async fn import(
    _backend: &Backend,
    _itch: Option<Arc<ItchStoreRef>>,
    _sideload: Option<Arc<SideloadStore>>,
) -> Result<LutrisSummary> {
    anyhow::bail!("itch.io support is not compiled in this build")
}

#[cfg(feature = "store-itch")]
async fn apply_plans(
    backend: &Backend,
    plans: Vec<irori_itch::itch_app_import::ItchAppPlan>,
    itch: Option<&irori_itch::ItchStore>,
    sideload: Option<&SideloadStore>,
) -> Result<LutrisSummary> {
    use irori_core::{GameId, InstallPlatform, Runner, Store as _};
    use irori_itch::itch_app_import::{
        ItchAppCave, ItchAppImportReport, ItchAppImported, ItchAppSkip,
    };
    use irori_sideload::{SideloadApp, SideloadPlatform};
    use irori_ui::hooks::LutrisSkip;

    let mut summary = LutrisSummary {
        launcher: Some(LAUNCHER.into()),
        ..Default::default()
    };
    let mut found_dirs: Vec<PathBuf> = Vec::new();
    let mut imported_dirs: Vec<PathBuf> = Vec::new();
    let mut all_caves: Vec<ItchAppCave> = Vec::new();

    for plan in plans {
        summary.warnings.extend(plan.warnings);
        found_dirs.extend(plan.found_dirs);
        summary.found += plan.caves.len() + plan.skipped.len();
        for skip in plan.skipped {
            let skip: ItchAppSkip = skip;
            summary.skipped.push(LutrisSkip {
                title: skip.title,
                reason: skip.reason,
                detail: skip.detail,
            });
        }
        all_caves.extend(plan.caves);
    }

    if let Some(store) = itch {
        if !backend.settings.app().itch_io {
            backend.settings.update_app(|s| s.itch_io = true);
        }
        let report: ItchAppImportReport = store.import_from_itch_app(&all_caves).await?;
        summary.imported += report.imported.len();
        summary.matched += report.matched.len();
        for item in report.imported.iter().chain(report.matched.iter()) {
            let item: &ItchAppImported = item;
            imported_dirs.push(item.install_path.clone());
            let id = GameId::new(Runner::Itch, item.app_name.as_str());
            crate::lutris::apply_imported_user_data(
                backend,
                &id,
                crate::lutris::ImportedUserData {
                    favourite: false,
                    hidden: false,
                    categories: &[],
                    playtime_minutes: item.seconds_run / 60,
                    last_played: item.last_played.as_deref(),
                    cover: None,
                },
                &mut summary,
            );
        }
    } else if let Some(store) = sideload {
        for cave in &all_caves {
            let exe = cave.install_path.join(&cave.executable);
            let exe_text = exe.display().to_string();
            let existing = store
                .games()
                .into_iter()
                .find(|g| g.install.as_ref().is_some_and(|i| i.executable == exe_text));
            let id = if let Some(game) = existing {
                summary.matched += 1;
                game.id()
            } else {
                let platform = match cave.platform {
                    InstallPlatform::Windows => SideloadPlatform::Windows,
                    InstallPlatform::Mac => SideloadPlatform::Mac,
                    InstallPlatform::Linux | InstallPlatform::Browser => SideloadPlatform::Linux,
                };
                match store
                    .add_app(SideloadApp {
                        title: cave.title.clone(),
                        executable: Some(exe),
                        platform,
                        install_folder: Some(cave.install_path.clone()),
                        ..Default::default()
                    })
                    .await
                {
                    Ok(id) => {
                        summary.imported += 1;
                        id
                    }
                    Err(e) => {
                        summary.skipped.push(LutrisSkip {
                            title: cave.title.clone(),
                            reason: "failed".into(),
                            detail: Some(format!("{e:#}")),
                        });
                        continue;
                    }
                }
            };
            imported_dirs.push(cave.install_path.clone());
            crate::lutris::apply_imported_user_data(
                backend,
                &id,
                crate::lutris::ImportedUserData {
                    favourite: false,
                    hidden: false,
                    categories: &[],
                    playtime_minutes: cave.seconds_run / 60,
                    last_played: cave.last_played.as_deref(),
                    cover: None,
                },
                &mut summary,
            );
        }
    } else {
        for cave in all_caves {
            summary.skipped.push(LutrisSkip {
                title: cave.title,
                reason: "unavailable".into(),
                detail: None,
            });
        }
    }

    if let Ok(Err(e)) = irori_core::task::spawn_blocking(move || {
        irori_core_io::fs_guard::OtherLaunchers::set_found(LAUNCHER, found_dirs)?;
        irori_core_io::fs_guard::OtherLaunchers::note_imported(LAUNCHER, imported_dirs)
    })
    .await
    {
        tracing::warn!("recording {LAUNCHER}'s folders: {e:#}");
    }

    backend.refresh_all(false).await;
    Ok(summary)
}

#[cfg(all(test, feature = "store-itch"))]
#[allow(clippy::unwrap_used, reason = "unit test helper or assertion")]
mod tests {
    use std::path::Path;
    use std::sync::OnceLock;

    use irori_core::{ExecutableSource, GameId, InstallPlatform, Paths, Runner};
    use irori_core_io::fs_guard::{OtherLaunchers, check_other_launchers};
    use irori_itch::itch_app_import::{ItchAppCave, ItchAppPlan};
    use irori_itch::{ItchStore, Layout};
    use irori_sideload::SideloadStore;

    use super::*;

    fn test_root() -> &'static Path {
        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().unwrap();
            let _ = Paths::init(Paths::under(tmp.path()));
            tmp
        })
        .path()
    }

    fn plan_fixture(dir: &Path) -> (ItchAppPlan, PathBuf) {
        let game_dir = dir.join("apps/hollow-indie");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("game.x86_64"), b"\x7fELF\x02\x01\x01\0").unwrap();
        let plan = ItchAppPlan {
            caves: vec![ItchAppCave {
                game_id: 42,
                title: "Hollow Indie".into(),
                install_path: game_dir.clone(),
                platform: InstallPlatform::Linux,
                upload_id: 7,
                revision: "build:12".into(),
                version: "1.2.0".into(),
                executable: "game.x86_64".into(),
                executable_source: ExecutableSource::Manifest,
                executable_ambiguous: false,
                size: 512,
                seconds_run: 5400,
                last_played: Some("2025-06-01T10:00:00Z".into()),
            }],
            skipped: Vec::new(),
            warnings: Vec::new(),
            found_dirs: vec![game_dir.clone()],
        };
        (plan, game_dir)
    }

    #[tokio::test]
    async fn enables_itch_store_merges_playtime_and_guards_cave_folders() {
        let _ = test_root();
        let tmp = tempfile::tempdir().unwrap();
        let (plan, game_dir) = plan_fixture(tmp.path());

        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
        backend.settings.update_app(|s| s.itch_io = false);
        let settings_fn = {
            let s = backend.settings.clone();
            Arc::new(move || s.app())
        };
        let store = ItchStore::with_layout(
            backend.bus.clone(),
            settings_fn,
            Layout {
                config: tmp.path().join("irori-itch-cfg"),
                cache: tmp.path().join("irori-itch-cache"),
            },
            "http://127.0.0.1:1",
        );

        let id = GameId::new(Runner::Itch, "42");
        backend.userdata.update(Some(&id), |u| {
            let pt = u.playtime.entry(id.key()).or_default();
            pt.total_minutes = 30;
        });

        let summary = apply_plans(&backend, vec![plan.clone()], Some(&store), None)
            .await
            .unwrap();
        assert_eq!(summary.found, 1);
        assert_eq!(summary.imported, 1);
        assert_eq!(summary.playtime_games, 1);
        assert!(
            backend.settings.app().itch_io,
            "explicit import enables itch store"
        );

        // 5400s == 90 min > existing 30 min -> max-merged to 90 min.
        let snap = backend.userdata.snapshot();
        let pt = snap.playtime.get(&id.key()).unwrap();
        assert_eq!(pt.total_minutes, 90);
        assert_eq!(pt.last_played.as_deref(), Some("2025-06-01T10:00:00Z"));

        // Re-importing never double-counts playtime.
        let second = apply_plans(&backend, vec![plan], Some(&store), None)
            .await
            .unwrap();
        assert_eq!(second.imported, 0);
        assert_eq!(second.matched, 1);
        assert_eq!(
            backend.userdata.snapshot().playtime[&id.key()].total_minutes,
            90
        );

        // OtherLaunchers protects the imported itch cave directory from deletion.
        let protected = OtherLaunchers::load().resolved();
        let resolved = std::fs::canonicalize(&game_dir).unwrap();
        let err = check_other_launchers(&resolved, &protected).unwrap_err();
        assert!(err.to_string().contains("itch"), "{err:#}");
    }

    #[tokio::test]
    async fn falls_back_to_sideload_store_when_itch_store_is_unavailable() {
        let _ = test_root();
        let tmp = tempfile::tempdir().unwrap();
        let (plan, _) = plan_fixture(tmp.path());

        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
        let settings_fn = {
            let s = backend.settings.clone();
            Arc::new(move || s.app())
        };
        let sideload = SideloadStore::with_config_dir(
            backend.bus.clone(),
            settings_fn,
            tmp.path().join("sideload-cfg"),
        );

        let summary = apply_plans(&backend, vec![plan.clone()], None, Some(&sideload))
            .await
            .unwrap();
        assert_eq!(summary.imported, 1);
        assert_eq!(summary.matched, 0);

        let again = apply_plans(&backend, vec![plan], None, Some(&sideload))
            .await
            .unwrap();
        assert_eq!(again.imported, 0);
        assert_eq!(again.matched, 1);
    }
}
