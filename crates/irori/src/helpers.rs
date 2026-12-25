//! Early helper-mode dispatch when `irori` is re-invoked for sign-in dialogs,
//! elevated Windows helpers, or self-update installation.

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
    safe_mode: bool,
    backend: &irori_services::Backend,
    cx: &mut gpui_kit::App,
) {
    let prefs = backend.settings.app().ui.clone();
    let pack = (!prefs.theme_name.trim().is_empty()).then_some(prefs.theme_name.as_str());
    let state_dir = irori_core::Paths::get().state_dir();
    match irori_extensions::BootSentinel::check_and_arm(&state_dir, safe_mode, pack, &[]) {
        Ok(d) if d.suppress_addons() => {
            backend.ext_host.set_suppressed(true);
            tracing::warn!(?d, "safe recovery mode: packs and extensions suppressed");
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("boot sentinel check failed: {e:#}"),
    }
    irori_ui::theme::apply(&prefs, None, cx);
    cx.defer(move |_| irori_extensions::BootSentinel::clear_after_first_frame(&state_dir));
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
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--steam-next-hud")) {
        let args = std::env::args_os().skip(2).collect::<Vec<_>>();
        std::process::exit(irori_runtime::next_hud::session::steam_command(&args)?);
    }
    super::isolate_mangohud_env();
    super::isolate_appimage_portable_xdg();
    Ok(())
}
