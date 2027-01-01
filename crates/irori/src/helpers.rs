//! Early helper-mode dispatch when `irori` is re-invoked for sign-in dialogs,
//! elevated Windows helpers, or self-update installation.

#[cfg(any(feature = "feature-extensions", feature = "feature-studio"))]
pub(crate) fn open_cli_addons(
    cli: &crate::cli::Cli,
    open: impl FnOnce(Box<dyn FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App)>),
) {
    let studio = cli.theme_studio && !cli.safe_mode && cli.addon.is_none() && cli.ext_dev.is_none();
    #[cfg(feature = "feature-extensions")]
    let watch = cli.pack_dev.is_some();
    #[cfg(feature = "feature-extensions")]
    let addons = watch || cli.addon.is_some() || cli.ext_dev.is_some();
    #[cfg(not(feature = "feature-extensions"))]
    let addons = false;
    if studio || addons {
        #[cfg(feature = "feature-extensions")]
        let (a, d) = (cli.addon.clone(), cli.ext_dev.clone());
        open(Box::new(move |w, cx| {
            #[cfg(feature = "feature-extensions")]
            if watch {
                irori_extensions_ui::watch_pack_edits(w, cx);
            }
            if studio {
                if let Some(open) = irori_ui::hooks::studio::hooks(cx).and_then(|h| h.open_studio) {
                    open(w, cx);
                }
            } else {
                #[cfg(feature = "feature-extensions")]
                irori_extensions_ui::handle_cli_addons(a, d, w, cx);
            }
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

pub(crate) fn prepare_boot_safety(
    cli: &crate::cli::Cli,
    icon_overlay: crate::icons::IconOverlayHandle,
    b: &irori_services::Backend,
) -> impl FnOnce(&mut gpui_kit::App) + use<> {
    let ui = b.settings.app().ui.clone();
    let mut prefs = b
        .boot_guard
        .begin_startup_prefs(cli.safe_mode, &b.ext_host, ui);
    // A Keep can finish writing settings just before the process exits. Do
    // not tell the user it was discarded if both halves already committed.
    if !b.boot_guard.is_suppressed() {
        match b.packs.recover_keep(&prefs.pack_slots) {
            Ok(Some(id)) if b.boot_guard.discarded_trial().as_ref() == Some(&id) => {
                drop(b.boot_guard.take_discarded_trial());
            }
            Err(e) => tracing::warn!("unable to recover interrupted Keep: {e:#}"),
            _ => {}
        }
    }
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
    let (desktop, icons) = if b.boot_guard.is_suppressed() {
        prefs.pack_slots.clear();
        (None, None)
    } else {
        if let Some(dir) = cli.pack_dev.as_deref()
            && let Err(err) = b.packs.start_dev_watch(dir)
        {
            tracing::warn!("--pack-dev {}: {err:#}", dir.display());
        }
        let view = irori_packs::composition::PackComposition::active(&b.packs, &prefs.pack_slots);
        irori_ui::pack_theme::load_desktop_assets(&view)
    };
    move |cx| {
        *icon_overlay.0.write() = icons.unwrap_or_default();
        cx.set_global(icon_overlay);
        irori_ui::pack_theme::stage_prepared_pack(desktop, cx);
        irori_ui::theme::apply(&prefs, None, cx);
    }
}

#[cfg(test)]
fn apply_boot_safety(
    cli: &crate::cli::Cli,
    icons: crate::icons::IconOverlayHandle,
    backend: &irori_services::Backend,
    cx: &mut gpui_kit::App,
) {
    prepare_boot_safety(cli, icons, backend)(cx);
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
