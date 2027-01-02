use gpui_kit::{TestAppContext, VisualTestContext, px, size};
use irori_settings_schema::{ThemePreference, UiPrefs};

use super::*;
use crate::palette::view::{Host, Level, PaletteView};
use crate::palette::viewer::allowed_in_viewer_mode;

#[test]
fn theme_mode_entries_omit_active_mode_and_resolve_i18n() {
    irori_ui::i18n::register(crate::strings::CATALOGS);
    for active in [
        ThemePreference::System,
        ThemePreference::Dark,
        ThemePreference::Light,
    ] {
        let entries = theme_mode_entries(active);
        assert_eq!(entries.len(), 2);
        for (entry, target) in entries {
            assert!(!entry.label.trim().is_empty());
            assert!(!entry.label.starts_with("shell."));
            assert!(entry.icon.is_some());
            assert!(!entry.quick_launch, "theme mode rows stay in main window");
            match target {
                PaletteTarget::SetThemeMode(mode) => assert_ne!(mode, active),
                _ => panic!("expected SetThemeMode target"),
            }
        }
    }
}

#[test]
fn apply_theme_name_updates_mode_and_clears_conflicting_desktop_pack() {
    let mut ui = UiPrefs {
        theme: ThemePreference::Dark,
        theme_name: String::new(),
        ..Default::default()
    };
    ui.pack_slots.primary_pack = Some("community.neon".into());
    ui.pack_slots.desktop_pack = Some("community.retro".into());
    ui.pack_slots.sound_pack = Some("community.sfx".into());

    // Selecting a light-only theme switches mode to Light and clears desktop/primary packs
    // while leaving unrelated asset slots intact.
    apply_theme_name_to_prefs(
        &mut ui,
        "Catppuccin Latte".into(),
        true,
        Some(false),
        false,
        true,
    );
    assert_eq!(ui.theme, ThemePreference::Light);
    assert_eq!(ui.theme_name, "Catppuccin Latte");
    assert_eq!(ui.pack_slots.primary_pack, None);
    assert_eq!(ui.pack_slots.desktop_pack, None);
    assert_eq!(ui.pack_slots.sound_pack.as_deref(), Some("community.sfx"));

    // Selecting default theme on a followed desktop switches back to System.
    apply_theme_name_to_prefs(&mut ui, String::new(), false, None, true, false);
    assert_eq!(ui.theme, ThemePreference::System);
    assert!(ui.theme_name.is_empty());
}

#[cfg(feature = "feature-extensions")]
#[test]
fn toggle_pack_slots_activates_clears_override_and_toggles_off() {
    let mut slots = PackSlotsPrefs {
        desktop_pack: Some("pack.override".into()),
        sound_pack: Some("pack.sfx".into()),
        ..Default::default()
    };

    // Activating a new pack sets primary_pack and clears conflicting desktop_pack.
    slots = toggle_pack_slots(&slots, "pack.midnight");
    assert_eq!(slots.primary_pack.as_deref(), Some("pack.midnight"));
    assert_eq!(slots.desktop_pack, None);
    assert_eq!(slots.sound_pack.as_deref(), Some("pack.sfx"));

    // Clicking the active pack toggles it back off.
    slots = toggle_pack_slots(&slots, "pack.midnight");
    assert_eq!(slots.effective_desktop_pack(), None);
    assert_eq!(slots.sound_pack.as_deref(), Some("pack.sfx"));
}

#[cfg(feature = "feature-extensions")]
#[test]
fn plugin_toggle_guard_blocks_unsafe_and_readonly_states() {
    use irori_extensions::{ExtensionManifest, ExtensionPermissions};

    let make_ext = |status: ExtensionStatus, auto_disabled: bool| InstalledExtensionInfo {
        manifest: ExtensionManifest {
            manifest_version: 1,
            id: "community.sample".into(),
            name: "Sample".into(),
            version: "1.0.0".into(),
            api_version: "1".into(),
            entry: "index.js".into(),
            permissions: ExtensionPermissions::default(),
        },
        bundle_dir: std::path::PathBuf::new(),
        bundle_sha256: String::new(),
        grant: None,
        pending_upgrade: None,
        enabled: true,
        auto_disabled,
        suppressed: false,
        status,
    };

    let active = make_ext(ExtensionStatus::Active, false);
    assert_eq!(
        plugin_toggle_guard(&active, false, false),
        PluginToggleGuard::Eligible
    );
    assert_eq!(
        plugin_toggle_guard(&active, true, false),
        PluginToggleGuard::SafeMode
    );
    assert_eq!(
        plugin_toggle_guard(&active, false, true),
        PluginToggleGuard::ViewerMode
    );

    let auto_off = make_ext(ExtensionStatus::AutoDisabled, true);
    assert_eq!(
        plugin_toggle_guard(&auto_off, false, false),
        PluginToggleGuard::AutoDisabled
    );

    let pending = make_ext(ExtensionStatus::PendingUpgrade, false);
    assert_eq!(
        plugin_toggle_guard(&pending, false, false),
        PluginToggleGuard::PendingUpgrade
    );

    let bad = make_ext(ExtensionStatus::GrantError("tampered".into()), false);
    assert_eq!(
        plugin_toggle_guard(&bad, false, false),
        PluginToggleGuard::GrantError
    );
}

#[test]
fn viewer_mode_allows_theme_switching_but_blocks_plugin_toggles() {
    assert!(allowed_in_viewer_mode(&PaletteTarget::SetThemeMode(
        ThemePreference::Dark
    )));
    assert!(allowed_in_viewer_mode(&PaletteTarget::OpenThemeAndPacks));
    assert!(allowed_in_viewer_mode(&PaletteTarget::SetBundledTheme(
        "Catppuccin Mocha".into()
    )));
    #[cfg(feature = "feature-extensions")]
    {
        assert!(!allowed_in_viewer_mode(&PaletteTarget::OpenPlugins));
        assert!(!allowed_in_viewer_mode(&PaletteTarget::TogglePlugin {
            ext_id: "community.sample".into(),
            name: "Sample".into(),
            enable: true,
            is_store_adapter: false,
        }));
    }
}

#[gpui_kit::test]
fn palette_theme_and_packs_level_applies_live_stays_open_and_returns_on_escape(
    cx: &mut TestAppContext,
) {
    let (backend, _) = crate::shell::title_bar_tests::start(cx);
    cx.update(|_| {
        backend.settings.update_app(|a| {
            a.ui.theme = ThemePreference::System;
            a.ui.theme_name.clear();
            a.ui.pack_slots.primary_pack = Some("community.old-pack".into());
        });
    });

    let window = cx.open_window(size(px(900.), px(640.)), |window, cx| {
        PaletteView::new(Host::Dialog, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    let view = window.root(&mut vcx).expect("palette root");

    // Enter Theme & Packs sub-level.
    vcx.update(|window, cx| {
        PaletteView::confirm_target(
            &view,
            Host::Dialog,
            PaletteTarget::OpenThemeAndPacks,
            window,
            cx,
        );
    });
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| view.read(cx).level().clone()),
        Level::ThemeAndPacks
    );

    // Confirming Dark mode inside Level::ThemeAndPacks applies live AND keeps sub-level open.
    vcx.update(|window, cx| {
        PaletteView::confirm_target(
            &view,
            Host::Dialog,
            PaletteTarget::SetThemeMode(ThemePreference::Dark),
            window,
            cx,
        );
    });
    vcx.run_until_parked();
    assert_eq!(backend.settings.app().ui.theme, ThemePreference::Dark);
    assert_eq!(
        vcx.read(|cx| view.read(cx).level().clone()),
        Level::ThemeAndPacks
    );

    // Confirming a bundled theme applies it live and clears the conflicting desktop pack slot.
    vcx.update(|window, cx| {
        PaletteView::confirm_target(
            &view,
            Host::Dialog,
            PaletteTarget::SetBundledTheme("Irori Day".into()),
            window,
            cx,
        );
    });
    vcx.run_until_parked();
    let ui = backend.settings.app().ui.clone();
    assert_eq!(ui.theme_name, "Irori Day");
    assert_eq!(ui.pack_slots.effective_desktop_pack(), None);
    assert_eq!(
        vcx.read(|cx| view.read(cx).level().clone()),
        Level::ThemeAndPacks
    );

    // Back returns to Root cleanly.
    vcx.update(|window, cx| {
        PaletteView::confirm_target(&view, Host::Dialog, PaletteTarget::Back, window, cx);
    });
    vcx.run_until_parked();
    assert_eq!(vcx.read(|cx| view.read(cx).level().clone()), Level::Root);
}
