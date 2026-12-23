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

pub(crate) fn apply_theme(
    prefs: &irori_core::settings::UiPrefs,
    window: Option<&mut gpui_kit::Window>,
    cx: &mut gpui_kit::App,
) {
    let suppressed = irori_ui::backend(cx).ext_host.is_suppressed();
    let eff = irori_extensions::BootSentinel::effective_ui_prefs(suppressed, prefs.clone());
    irori_ui::theme::apply(&eff, window, cx);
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
            tracing::warn!(
                ?d,
                "safe recovery mode: user packs and extensions suppressed"
            );
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("boot sentinel check failed: {e:#}"),
    }
    apply_theme(&prefs, None, cx);
    cx.defer(move |_| irori_extensions::BootSentinel::clear_after_first_frame(&state_dir));
}
