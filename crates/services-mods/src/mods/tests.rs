use super::*;

#[test]
fn proxy_dlls_join_the_users_overrides() {
    let mut env = std::collections::BTreeMap::new();
    env.insert(
        "WINEDLLOVERRIDES".to_string(),
        "winhttp=b;d3d11=n".to_string(),
    );
    let directives = irori_mods::loaders::UnityProxyDirectives {
        native_builtin: vec!["dinput8".into(), "winhttp".into()],
        builtin_only: vec!["version".into()],
    };
    loaders::apply_proxy_directives(&directives, &mut env);
    assert_eq!(
        env["WINEDLLOVERRIDES"],
        "d3d11=n;dinput8=n,b;winhttp=n,b;version=b"
    );

    // Steam launch extras must split active (n,b) from suppressed (b) overrides.
    let mut extras = irori_services::steam_launch_compose::SteamGameLaunchExtras::default();
    crate::launch_hook::apply_mods_env_to_steam_extras(&env, &mut extras);
    assert!(extras.has_mod_dlls);
    assert_eq!(
        extras.active_dll_overrides,
        vec!["d3d11", "dinput8", "winhttp"]
    );
    assert_eq!(extras.inactive_dll_overrides, vec!["version"]);

    let mut empty = std::collections::BTreeMap::new();
    loaders::apply_proxy_directives(
        &irori_mods::loaders::UnityProxyDirectives::default(),
        &mut empty,
    );
    assert!(empty.is_empty());
}

#[test]
fn script_extender_loaders_are_found_in_the_game_or_a_mod() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = vec![("skse".to_string(), vec!["SKSE64_Loader.exe".to_string()])];
    assert_eq!(
        irori_mods::loaders::find_extender_loader(tmp.path(), &mods, &["skse64_loader.exe"])
            .as_deref(),
        Some("SKSE64_Loader.exe")
    );
    std::fs::write(tmp.path().join("skse64_loader.EXE"), b"MZ").unwrap();
    assert_eq!(
        irori_mods::loaders::find_extender_loader(tmp.path(), &mods, &["skse64_loader.exe"])
            .as_deref(),
        Some("skse64_loader.EXE")
    );
    assert_eq!(
        irori_mods::loaders::find_extender_loader(tmp.path(), &[], &["f4se_loader.exe"]),
        None
    );
}

#[test]
fn steam_proxy_sync_handles_empty_mod_list_on_launch_and_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("unity_game");
    std::fs::create_dir_all(game_dir.join("BepInEx/core")).unwrap();
    std::fs::create_dir_all(game_dir.join("MelonLoader/net6")).unwrap();
    std::fs::write(game_dir.join("UnityPlayer.dll"), b"MZ").unwrap();
    std::fs::write(game_dir.join("winhttp.dll"), b"MZ").unwrap();
    std::fs::write(game_dir.join("version.dll"), b"MZ").unwrap();

    let lib = ModLibrary::new(tmp.path().join("mods"));
    let list = ModList {
        unity_loader: Some(irori_mods::UnityModLoader::BepInEx),
        ..Default::default()
    };
    assert!(!list.any_enabled());
    lib.save(&list).unwrap();

    let directives = loaders::game_proxy_directives(&lib, &game_dir).unwrap();
    assert_eq!(directives.native_builtin, vec!["winhttp"]);
    assert_eq!(directives.builtin_only, vec!["version"]);

    // Launch (enable=true) enables winhttp and disables competing unmanaged version.
    let (enable_on_launch, disable_on_launch) = loaders::steam_proxy_sync_plan(&directives, true);
    assert_eq!(enable_on_launch, vec!["winhttp"]);
    assert_eq!(disable_on_launch, vec!["version"]);

    // Exit cleanup (enable=false) removes winhttp from user.reg even though list.mods is empty.
    let (enable_on_exit, disable_on_exit) = loaders::steam_proxy_sync_plan(&directives, false);
    assert!(enable_on_exit.is_empty());
    assert_eq!(disable_on_exit, vec!["winhttp"]);
}

#[test]
fn unity_loader_detection_and_toggle_sync_stay_consistent() {
    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("unity");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(game_dir.join("UnityPlayer.dll"), b"MZ").unwrap();

    let lib = ModLibrary::new(tmp.path().join("mods"));
    let app = irori_settings_schema::AppSettings::default();
    let mut list = ModList::default();

    let add_mod = |lib: &ModLibrary, list: &mut ModList, name: &str, files: &[&str]| -> String {
        let staging = lib.staging().unwrap();
        let tree = staging.path().join("tree");
        for rel in files {
            let p = tree.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        lib.add(
            list,
            &tree,
            new_entry(
                name.into(),
                None,
                ModSource::Archive {
                    file_name: format!("{name}.zip"),
                },
            ),
            None,
            &app,
        )
        .unwrap()
    };

    let bep_id = add_mod(
        &lib,
        &mut list,
        "BepInExPack",
        &[
            "BepInEx/core/BepInEx.dll",
            "winhttp.dll",
            "doorstop_config.ini",
        ],
    );
    let melon_id = add_mod(
        &lib,
        &mut list,
        "MelonLoader",
        &["MelonLoader/net6/MelonLoader.dll", "version.dll"],
    );
    list.get_mut(&melon_id).unwrap().enabled = false;
    list.unity_loader = Some(irori_mods::UnityModLoader::BepInEx);

    let detected = loaders::detect_unity_loader(&game_dir, &lib, &list, "").unwrap();
    assert_eq!(detected.active, irori_mods::UnityModLoader::BepInEx);
    assert!(detected.bepinex_installed);
    assert!(detected.melonloader_installed);
    assert!(!detected.bepinex_in_game_dir);

    // Manually disabling the only managed BepInEx mod clears stale explicit selection.
    list.get_mut(&bep_id).unwrap().enabled = false;
    loaders::sync_unity_loader_after_toggle(&lib, Some(&game_dir), &mut list, Some(&bep_id), false);
    assert_eq!(list.unity_loader, None);
    let after_off = loaders::detect_unity_loader(&game_dir, &lib, &list, "").unwrap();
    assert_eq!(after_off.active, irori_mods::UnityModLoader::Off);

    // Manually enabling MelonLoader syncs explicit selection if previously forced Off.
    list.unity_loader = Some(irori_mods::UnityModLoader::Off);
    list.get_mut(&melon_id).unwrap().enabled = true;
    loaders::sync_unity_loader_after_toggle(
        &lib,
        Some(&game_dir),
        &mut list,
        Some(&melon_id),
        true,
    );
    assert_eq!(
        list.unity_loader,
        Some(irori_mods::UnityModLoader::MelonLoader)
    );
}

#[test]
fn nexus_domains_come_from_choice_mods_or_title() {
    let mut list = ModList::default();
    assert_eq!(nexus_domain_of(&list, "Stardew Valley"), "stardewvalley");
    list.mods.push(ModEntry {
        source: ModSource::Nexus {
            domain: "skyrimspecialedition".into(),
            mod_id: 1,
            file_id: 2,
        },
        ..new_entry(
            "SkyUI".into(),
            None,
            ModSource::Archive {
                file_name: String::new(),
            },
        )
    });
    assert_eq!(
        nexus_domain_of(&list, "The Elder Scrolls V: Skyrim Special Edition"),
        "skyrimspecialedition"
    );
    list.nexus_domain = Some("skyrim".into());
    assert_eq!(nexus_domain_of(&list, "x"), "skyrim");
}

#[test]
fn archive_names_drop_nexus_suffixes() {
    assert_eq!(
        name_from_archive("SkyUI_5_2_SE-12604-5-2SE-1572000000.7z"),
        "SkyUI 5 2 SE"
    );
    assert_eq!(name_from_archive("Better-Bags-1.2.zip"), "Better-Bags-1.2");
    assert_eq!(name_from_archive(".zip"), "Mod");
}

#[test]
fn nxm_registration_avoids_nix_store_paths_and_quotes_windows_commands() {
    let nix = irori_core_io::host::resolve_external_command(
        None,
        None,
        None,
        Some(Path::new(
            "/nix/store/abc-irori-unwrapped/bin/.irori-wrapped",
        )),
        None,
        Some(Path::new("/home/u")),
        true,
    )
    .unwrap();
    #[cfg(target_os = "linux")]
    {
        let entry = irori_extras::shortcuts::desktop::nxm_handler_entry(&nix.into());
        assert!(entry.contains("Exec=irori %u\n"), "{entry}");
        assert!(!entry.contains("/nix/store/"), "{entry}");
    }
    #[cfg(not(target_os = "linux"))]
    assert_eq!(nix.program, "irori");

    let win = irori_core_io::host::ExternalCommand {
        program: r"C:\Program Files\Irori\irori.exe".into(),
        args: vec![],
        working_dir: None,
    };
    assert_eq!(
        nxm_windows_command(&win),
        r#""C:\Program Files\Irori\irori.exe" "%1""#
    );
}

#[test]
fn fomod_target_prefix_falls_back_to_layout_rules_for_non_bethesda_games() {
    let tmp = tempfile::tempdir().unwrap();
    let touch = |root: &Path, rel: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    };

    let bethesda = tmp.path().join("skyrim");
    touch(&bethesda, "Data/Skyrim.esm");
    let bethesda_built = tmp.path().join("skyrim_built");
    touch(&bethesda_built, "custom/file.ini");
    assert_eq!(fomod_target_prefix(&bethesda_built, &bethesda, &[]), "Data");

    let tsushima = tmp.path().join("tsushima");
    touch(&tsushima, "cache_pc/psarc/base.psarc");
    let loose_built = tmp.path().join("tsushima_loose");
    touch(&loose_built, "gapack_bitmaps_z_Colorful_maps.psarc");
    assert_eq!(
        fomod_target_prefix(&loose_built, &tsushima, &[]),
        "cache_pc/psarc"
    );

    let mirrored_built = tmp.path().join("tsushima_mirrored");
    touch(&mirrored_built, "cache_pc/psarc/mod.psarc");
    assert_eq!(fomod_target_prefix(&mirrored_built, &tsushima, &[]), "");

    let unity = tmp.path().join("unity");
    touch(&unity, "Game.exe");
    let plugin_built = tmp.path().join("unity_plugin");
    touch(&plugin_built, "plugins/AlwaysCompass.dll");
    let installed_mods = vec![
        "BepInEx/core/BepInEx.dll".to_string(),
        "BepInEx/plugins/Other.dll".to_string(),
    ];
    assert_eq!(
        fomod_target_prefix(&plugin_built, &unity, &installed_mods),
        "BepInEx"
    );
}

#[test]
fn effective_mod_files_excludes_disabled_paths_case_insensitively() {
    let files = vec![
        "Data/Textures/HUD.dds".to_string(),
        "Data/Meshes/Sword.nif".to_string(),
    ];
    let excluded = vec!["data/textures/hud.dds".to_string()];
    let remaining = effective_mod_files(files, Some(&excluded));
    assert_eq!(remaining, vec!["Data/Meshes/Sword.nif"]);
    let conflicts = irori_mods::conflicts::find(
        &[
            ("a", &remaining),
            ("b", &["Data/Textures/HUD.dds".to_string()]),
        ],
        |_| false,
    );
    assert!(conflicts.is_empty());
}

#[test]
fn enabled_mod_paths_omits_replaced_disabled_and_excluded_files() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = ModLibrary::new(tmp.path().join("mods"));
    let app = irori_settings_schema::AppSettings::default();
    let mut list = ModList::default();

    let add_mod = |lib: &ModLibrary, list: &mut ModList, name: &str, files: &[&str]| -> String {
        let staging = lib.staging().unwrap();
        let tree = staging.path().join("tree");
        for rel in files {
            let p = tree.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        lib.add(
            list,
            &tree,
            new_entry(
                name.into(),
                None,
                ModSource::Archive {
                    file_name: format!("{name}.zip"),
                },
            ),
            None,
            &app,
        )
        .unwrap()
    };

    let loader_id = add_mod(
        &lib,
        &mut list,
        "BepInExPack",
        &["BepInEx/core/BepInEx.dll", "winhttp.dll"],
    );
    let old_flat_id = add_mod(&lib, &mut list, "AlwaysCompass", &["AlwaysCompass.dll"]);
    let disabled_id = add_mod(&lib, &mut list, "DisabledMod", &["Other/mod.dll"]);
    list.mods
        .iter_mut()
        .find(|m| m.id == disabled_id)
        .unwrap()
        .enabled = false;
    list.disabled_files
        .insert(loader_id, vec!["winhttp.dll".to_string()]);

    let paths = enabled_mod_paths(&lib, &list, Some(&old_flat_id));
    assert_eq!(paths, vec!["BepInEx/core/BepInEx.dll"]);
}

struct LoaderTestStore {
    games: Vec<Arc<GameInfo>>,
}

#[irori_core::async_trait]
impl irori_core::Store<irori_settings_schema::GameSettings> for LoaderTestStore {
    fn runner(&self) -> Runner {
        Runner::Gog
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<irori_core::UserInfo> {
        None
    }
    fn login_flow(&self) -> irori_core::LoginFlow {
        irori_core::LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<irori_core::UserInfo> {
        bail!("unsupported")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<irori_core::ExtraInfo> {
        Ok(Default::default())
    }
    async fn install_info(
        &self,
        app_name: &str,
        platform: irori_core::InstallPlatform,
        _: &irori_core::InstallInfoQuery,
    ) -> Result<irori_core::InstallInfo> {
        Ok(irori_core::InstallInfo {
            app_name: app_name.into(),
            platform,
            ..Default::default()
        })
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(
        &self,
        _: &str,
        _: &irori_core::InstallRequest,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::Outcome> {
        Ok(irori_core::Outcome::Done)
    }
    async fn update(
        &self,
        _: &str,
        _: &irori_core::UpdateRequest,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::Outcome> {
        Ok(irori_core::Outcome::Done)
    }
    async fn repair(
        &self,
        _: &str,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::Outcome> {
        Ok(irori_core::Outcome::Done)
    }
    async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: irori_core::InstallPlatform) -> Result<()> {
        Ok(())
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        Ok(())
    }
    async fn launch(
        &self,
        _: &str,
        _: &irori_settings_schema::LaunchRequest,
        _: irori_settings_schema::OpContext,
    ) -> Result<irori_core::LaunchPlan> {
        bail!("unsupported")
    }
}

#[test]
fn backend_set_script_extender_and_unity_loader_enforce_game_type_and_toggle() {
    let tmp = tempfile::tempdir().unwrap();
    let _ = Paths::init(Paths::under(tmp.path()));

    let skyrim_dir = tmp.path().join("skyrim");
    std::fs::create_dir_all(&skyrim_dir).unwrap();
    std::fs::write(skyrim_dir.join("SkyrimSE.exe"), b"MZ").unwrap();

    let unity_dir = tmp.path().join("unity");
    std::fs::create_dir_all(&unity_dir).unwrap();
    std::fs::write(unity_dir.join("UnityPlayer.dll"), b"MZ").unwrap();

    let make = |app: &str, title: &str, dir: &Path| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Gog),
                app_name: app.into(),
                title: title.into(),
                is_installed: true,
                platforms: vec![irori_core::InstallPlatform::Windows],
                install: Some(irori_core::InstalledInfo {
                    install_path: dir.to_string_lossy().into_owned(),
                    platform: irori_core::InstallPlatform::Windows,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let skyrim = make("be-skyrim-se", "Skyrim SE", &skyrim_dir);
    let unity = make("be-unity-game", "Valheim", &unity_dir);
    let (skyrim_id, unity_id) = (skyrim.id(), unity.id());
    let games = vec![skyrim, unity];
    let backend = irori_services::Backend::start_for_tests(move |_, _| {
        vec![Arc::new(LoaderTestStore { games }) as irori_settings_schema::DynStore]
    })
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while (backend.game(&skyrim_id).is_none() || backend.game(&unity_id).is_none())
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        use crate::ModsServiceExt as _;

        // Missing skse64_loader.exe: enabling refuses cleanly.
        assert!(backend.set_script_extender(&skyrim_id, true).await.is_err());

        // Present skse64_loader.exe: enabling sets targetExe, disabling clears it.
        std::fs::write(skyrim_dir.join("skse64_loader.exe"), b"MZ").unwrap();
        backend.set_script_extender(&skyrim_id, true).await.unwrap();
        assert!(
            backend
                .settings
                .game(&skyrim_id)
                .target_exe
                .ends_with("skse64_loader.exe")
        );
        backend
            .set_script_extender(&skyrim_id, false)
            .await
            .unwrap();
        assert!(backend.settings.game(&skyrim_id).target_exe.is_empty());

        // Custom targetExe is preserved when disabling script extender.
        backend.settings.set_game_value(
            &skyrim_id,
            "targetExe",
            Some(serde_json::Value::String("CustomLauncher.exe".into())),
        );
        backend
            .set_script_extender(&skyrim_id, false)
            .await
            .unwrap();
        assert_eq!(
            backend.settings.game(&skyrim_id).target_exe,
            "CustomLauncher.exe"
        );

        // set_unity_mod_loader rejects non-Unity game (Skyrim).
        assert!(
            backend
                .set_unity_mod_loader(&skyrim_id, irori_mods::UnityModLoader::BepInEx)
                .await
                .is_err()
        );

        // Seed managed BepInEx + MelonLoader mods on Unity game and switch between them.
        let lib = ModLibrary::for_game(&unity_id);
        let app = backend.settings.app();
        let mut list = ModList::default();
        let add_mod = |list: &mut ModList, name: &str, files: &[&str]| -> String {
            let staging = lib.staging().unwrap();
            let tree = staging.path().join("tree");
            for rel in files {
                let p = tree.join(rel);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, b"x").unwrap();
            }
            lib.add(
                list,
                &tree,
                new_entry(
                    name.into(),
                    None,
                    ModSource::Archive {
                        file_name: format!("{name}.zip"),
                    },
                ),
                None,
                &app,
            )
            .unwrap()
        };
        let bep_id = add_mod(
            &mut list,
            "BepInExPack",
            &["BepInEx/core/BepInEx.dll", "winhttp.dll"],
        );
        let melon_id = add_mod(
            &mut list,
            "MelonLoader",
            &["MelonLoader/net6/MelonLoader.dll", "version.dll"],
        );

        backend
            .set_unity_mod_loader(&unity_id, irori_mods::UnityModLoader::MelonLoader)
            .await
            .unwrap();
        let loaded = lib.load().unwrap();
        assert_eq!(
            loaded.unity_loader,
            Some(irori_mods::UnityModLoader::MelonLoader)
        );
        assert!(!loaded.get(&bep_id).unwrap().enabled);
        assert!(loaded.get(&melon_id).unwrap().enabled);

        let view = backend.mods(&unity_id).await.unwrap();
        assert!(view.script_extender.is_none());
        assert_eq!(
            view.unity_loader.as_ref().map(|u| u.active),
            Some(irori_mods::UnityModLoader::MelonLoader)
        );

        backend
            .set_unity_mod_loader(&unity_id, irori_mods::UnityModLoader::Off)
            .await
            .unwrap();
        let off_list = lib.load().unwrap();
        assert!(!off_list.get(&bep_id).unwrap().enabled);
        assert!(!off_list.get(&melon_id).unwrap().enabled);
    });
}
