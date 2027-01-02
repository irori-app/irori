//! Early helper-mode dispatch when `irori` is re-invoked for sign-in dialogs,
//! elevated Windows helpers, or self-update installation.

#[cfg(feature = "feature-extensions")]
pub(crate) fn open_cli_addons(
    cli: &crate::cli::Cli,
    open: impl FnOnce(Box<dyn FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App)>),
) {
    if cli.addon.is_some() || cli.ext_dev.is_some() {
        let (a, d) = (cli.addon.clone(), cli.ext_dev.clone());
        open(Box::new(move |w, cx| {
            irori_extensions_ui::handle_cli_addons(a, d, w, cx);
        }));
    }
}

pub(crate) fn maybe_run(args: &[String]) {
    let first = args.first().map(String::as_str);
    let rest = || args.iter().skip(1).cloned();
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if first == Some(irori_sign_in::SIGN_IN_FLAG) {
        std::process::exit(i32::from(irori_sign_in::main(rest())));
    }
    #[cfg(target_os = "windows")]
    if first == Some(irori_services::gpu_hide::HELPER_FLAG) {
        std::process::exit(irori_services::gpu_hide::helper_main(rest()));
    }
    #[cfg(target_os = "windows")]
    if first == Some(irori_services::windows_sandbox::HELPER_FLAG) {
        std::process::exit(irori_services::windows_sandbox::helper_main(rest()));
    }
    #[cfg(feature = "store-gog")]
    if first == Some(irori_gog_galaxy::HELPER_FLAG) {
        std::process::exit(irori_gog_galaxy::helper_main());
    }
    if first == Some(irori_services::self_update::HELPER_FLAG) {
        std::process::exit(irori_services::self_update::helper_main(rest()));
    }
}

pub(crate) fn apply_boot_safety(
    cli: &crate::cli::Cli,
    icon_overlay: crate::icons::IconOverlayHandle,
    b: &irori_services::Backend,
    cx: &mut gpui_kit::App,
) {
    cx.set_global(icon_overlay);
    let ui = b.settings.app().ui.clone();
    let mut prefs = b
        .boot_guard
        .begin_startup_prefs(cli.safe_mode, &b.ext_host, ui);
    if let Some(trial_id) = b.boot_guard.discarded_trial()
        && irori_packs::is_valid_pack_id(&trial_id)
    {
        let root = irori_core::Paths::get()
            .cache
            .join(irori_packs::PACK_TRIALS_DIR_NAME);
        b.spawn_blocking_erased(Box::new(move || {
            if let Err(e) = irori_packs::uninstall_pack_dir(&root, &root.join(&trial_id)) {
                tracing::warn!(trial_id, "cleanup discarded trial pack failed: {e:#}");
            }
        }));
    }
    if b.boot_guard.is_suppressed() {
        prefs.pack_slots.clear();
        if let Some(overlay) = cx.try_global::<crate::icons::IconOverlayHandle>().cloned() {
            overlay.clear(cx);
        }
        irori_ui::theme::apply(&prefs, None, cx);
        return;
    }
    irori_ui::theme::apply(&prefs, None, cx);
    let loaded = cli
        .pack_dev
        .as_deref()
        .and_then(load_dev_pack_dir)
        .or_else(|| {
            prefs.pack_slots.effective_desktop_pack().and_then(|id| {
                let root = irori_core::Paths::get().data.join("packs");
                irori_ui::pack_theme::load_installed_pack(&root, id)
            })
        });
    if let Some(pack) = loaded {
        if let Some(overlay) = cx.try_global::<crate::icons::IconOverlayHandle>().cloned() {
            let icons =
                crate::icons::IconOverlayStore::load_from_pack_dir(&pack.dir, &pack.discovered);
            if !icons.is_empty() {
                overlay.swap(icons, cx);
            }
        }
        irori_ui::pack_theme::set_active_pack(Some(pack), cx);
    }
}

fn load_dev_pack_dir(dir: &std::path::Path) -> Option<irori_ui::pack_theme::LoadedDesktopPack> {
    let bytes = std::fs::read(dir.join("manifest.json"))
        .map_err(|e| tracing::warn!("--pack-dev read {}: {e}", dir.display()))
        .ok()?;
    let discovered = irori_packs::DiscoveredAssets::discover_dir(dir).unwrap_or_default();
    let hint = dir.file_name().and_then(|n| n.to_str());
    let manifest = irori_packs::PackManifest::parse_bytes_with_profile(
        &bytes,
        irori_packs::ValidationProfile::LocalDraft,
        hint,
        Some(&discovered),
    )
    .map_err(|e| tracing::warn!("--pack-dev manifest {}: {e:#}", dir.display()))
    .ok()?;
    Some(irori_ui::pack_theme::LoadedDesktopPack {
        dir: dir.to_path_buf(),
        manifest,
        discovered,
        is_dev: true,
    })
}

pub(crate) fn arm_boot_sentinel(b: &irori_services::Backend) -> Option<std::path::PathBuf> {
    let (g, app) = (&b.boot_guard, b.settings.app());
    g.arm_first_window_for(&app, &b.ext_host)
}

pub(crate) fn clear_after_first_paint(dir: Option<std::path::PathBuf>, w: &gpui_kit::Window) {
    use irori_extensions::BootSentinel;
    if let Some(d) = dir {
        w.on_next_frame(move |w, _| {
            w.on_next_frame(move |_, _| BootSentinel::clear_after_first_frame(&d));
        });
    }
}

pub(crate) fn start_background_maintenance(backend: &irori_services::Backend) {
    #[cfg(target_os = "linux")]
    if irori_runtime::next_hud::supported() {
        backend.spawn(async {
            // Resolve the target for automatic HUD rows even if Settings is never opened.
            drop(irori_services::displays::cached_displays(false).await);
        });
        backend.spawn(async {
            loop {
                if let Err(err) =
                    irori_runtime::next_hud::run(irori_runtime::next_hud::Action::Daily, None).await
                {
                    tracing::warn!(%err, "MangoHud Next");
                }
                tokio::time::sleep(std::time::Duration::from_secs(86400)).await;
            }
        });
    }
    backend.spawn(async {
        let cache_dir = irori_core::Paths::get().cache.clone();
        if let Ok(Err(e)) = irori_core::task::spawn_blocking(move || {
            irori_extensions::sign_in::sweep_orphaned_signin_dirs(&cache_dir)
        })
        .await
        {
            tracing::warn!("sweeping orphaned sign-in dirs failed: {e:#}");
        }
    });
    #[cfg(feature = "store-recomp")]
    if let Some(recomp) = crate::stores::RECOMP.get().cloned() {
        let settings = backend.settings.clone();
        backend.spawn(async move {
            let mut rx = recomp.subscribe_pending_launch_options();
            loop {
                let batch = recomp.drain_pending_launch_options();
                if !batch.is_empty() {
                    let synced: Vec<String> = batch.iter().map(|(app, _)| app.clone()).collect();
                    let s = settings.clone();
                    if let Err(e) = irori_core::task::spawn_blocking(move || {
                        for (app_name, opts) in batch {
                            let id = irori_core::GameId::new(irori_core::Runner::Recomp, app_name);
                            let mut ov = s.overrides(&id);
                            if ov.merge_external_launch_options(
                                opts.args.as_deref(),
                                &opts.env,
                                &opts.wrappers,
                                opts.game_mode,
                                opts.mangohud,
                            ) {
                                s.replace_overrides(&id, ov);
                            }
                        }
                    })
                    .await
                    {
                        tracing::warn!("syncing imported recomp launch options: {e:#}");
                    } else if let Err(e) = recomp.mark_launch_options_imported(&synced).await {
                        tracing::warn!("marking recomp launch options imported: {e:#}");
                    }
                }
                if rx.changed().await.is_err() {
                    break;
                }
            }
        });
    }
}

pub(crate) fn log_filter(default: &str) -> tracing_subscriber::EnvFilter {
    log_filter_from(default, std::env::var("IRORI_LOG").ok().as_deref())
}

/// Build the tracing filter while stripping `comet` / `comet::*` directives from
/// `IRORI_LOG` so nested targets cannot bypass `comet=off` and leak GOG tokens.
fn log_filter_from(default: &str, env: Option<&str>) -> tracing_subscriber::EnvFilter {
    use tracing_subscriber::EnvFilter;
    let sanitized = env.map(|raw| {
        raw.split(',')
            .map(str::trim)
            .filter(|part| {
                let head = part.split_once('=').map_or(*part, |(t, _)| t);
                let target = head.split_once('[').map_or(head, |(t, _)| t).trim();
                !part.is_empty() && target != "comet" && !target.starts_with("comet::")
            })
            .collect::<Vec<_>>()
            .join(",")
    });
    let mut filter = sanitized
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(|s| EnvFilter::try_new(s).ok())
        .unwrap_or_else(|| {
            EnvFilter::new(default).add_directive("zbus::proxy=error".parse().unwrap_or_default())
        });
    if let Ok(d) = "comet=off".parse() {
        filter = filter.add_directive(d);
    }
    filter
}

#[cfg(test)]
mod tests;
#[cfg(target_os = "linux")]
pub(crate) fn prepare_linux_launch() -> anyhow::Result<()> {
    let first = std::env::args_os().nth(1);
    if first.as_deref() == Some(std::ffi::OsStr::new("--steam-next-hud")) {
        let args = std::env::args_os().skip(2).collect::<Vec<_>>();
        std::process::exit(irori_runtime::next_hud::session::steam_command(&args)?);
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("--toggle-hud")) {
        match irori_runtime::next_hud::session::toggle_hud() {
            Ok(_) => std::process::exit(0),
            Err(err) => {
                eprintln!("{err:#}");
                std::process::exit(1);
            }
        }
    }
    super::isolate_mangohud_env();
    super::isolate_appimage_portable_xdg();
    Ok(())
}
