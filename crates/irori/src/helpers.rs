//! Early helper-mode dispatch when `irori` is re-invoked for sign-in dialogs,
//! elevated Windows helpers, or self-update installation.

pub(crate) fn maybe_run(args: &[String]) {
    // Started by the login dialog to show a store's sign-in page.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if args.first().map(String::as_str) == Some(irori_sign_in::SIGN_IN_FLAG) {
        std::process::exit(i32::from(irori_sign_in::main(args.iter().skip(1).cloned())));
    }
    // Started as administrator to hide a graphics card from a game
    // (`irori_services::gpu_hide`): it does that and nothing else.
    #[cfg(target_os = "windows")]
    if args.first().map(String::as_str) == Some(irori_services::gpu_hide::HELPER_FLAG) {
        std::process::exit(irori_services::gpu_hide::helper_main(
            args.iter().skip(1).cloned(),
        ));
    }
    // Started as administrator for Windows sandbox setup, scoped ACLs,
    // outbound firewall rules, or teardown (`irori_services::windows_sandbox`).
    #[cfg(target_os = "windows")]
    if args.first().map(String::as_str) == Some(irori_services::windows_sandbox::HELPER_FLAG) {
        std::process::exit(irori_services::windows_sandbox::helper_main(
            args.iter().skip(1).cloned(),
        ));
    }
    // Started by GogStore to isolate GOG Galaxy's `comet` daemon in a child
    // process (`irori_gog_galaxy::host`).
    #[cfg(feature = "store-gog")]
    if args.first().map(String::as_str) == Some(irori_gog_galaxy::HELPER_FLAG) {
        std::process::exit(irori_gog_galaxy::helper_main());
    }
    // Started by "Restart to update" to put the downloaded update in once
    // the Irori that started it has quit (`irori_services::self_update`).
    if args.first().map(String::as_str) == Some(irori_services::self_update::HELPER_FLAG) {
        std::process::exit(irori_services::self_update::helper_main(
            args.iter().skip(1).cloned(),
        ));
    }
}

pub(crate) fn apply_boot_safety(
    safe_mode: bool,
    backend: &irori_services::Backend,
    cx: &mut gpui_kit::App,
) {
    let mut prefs = backend.settings.app().ui.clone();
    let custom_pack = (!prefs.theme_name.trim().is_empty()).then_some(prefs.theme_name.as_str());
    let state_dir = irori_core::Paths::get().state_dir();
    match irori_extensions::BootSentinel::check_and_arm(&state_dir, safe_mode, custom_pack, &[]) {
        Ok(decision) if decision.suppress_addons() => {
            backend.ext_host.set_suppressed(true);
            prefs.theme_name.clear();
            prefs.theme = irori_core::ThemePreference::System;
            tracing::warn!(
                ?decision,
                "safe recovery mode: user packs and extensions suppressed"
            );
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("boot sentinel check failed: {e:#}"),
    }
    irori_ui::theme::apply(&prefs, None, cx);
    cx.defer(move |_| irori_extensions::BootSentinel::clear_after_first_frame(&state_dir));
}
