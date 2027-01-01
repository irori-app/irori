//! Generate a fresh local inventory. None of the system user's settings,
//! account details, store records or installed assets participate.
use super::*;
use irori_packs::share::profile::Review;
use irori_settings_schema::settings::{
    PackLayoutPrefs, PackSlotsPrefs, ThemePreference, ThemeProfile, UiPrefs,
};
use std::fs;

fn preset(name: &str, pack: &str, icons: bool) -> ThemeProfile {
    let mut ui = UiPrefs {
        theme: ThemePreference::Dark,
        pack_layout: PackLayoutPrefs {
            game_page: true,
            home_regions: true,
            overlay_style: true,
            transitions: true,
            ..PackLayoutPrefs::FOLLOW
        },
        pack_slots: PackSlotsPrefs {
            primary_pack: Some(format!("community.{pack}")),
            bigpicture_pack: Some(format!("community.{pack}")),
            icon_pack: icons.then(|| "community.orbita".into()),
            glyph_pack: Some(PackSlotsPrefs::BUILTIN.into()),
            sound_pack: Some(PackSlotsPrefs::BUILTIN.into()),
            ..Default::default()
        },
        ..Default::default()
    };
    for &(id, _) in surfaces::EDITABLE {
        ui.scenes.update(id, |s| {
            s.layout = true;
            s.motion = true;
        });
    }
    ThemeProfile::capture(name.into(), &ui)
}

pub(super) fn generate(out: &Path) -> Result<()> {
    let root = out.join("demo");
    fs::create_dir(&root)?;
    let service = PacksService::new(root.join("data/packs"));
    let mut installed = 0;
    for folder in [
        out.to_owned(),
        out.join("components"),
        out.join("resources"),
    ] {
        for item in fs::read_dir(folder)? {
            let path = item?.path();
            if path.is_file() && path.to_string_lossy().ends_with(".irori-pack.zip") {
                service.install_zip(&path)?;
                installed += 1;
            }
        }
    }
    ensure!(
        installed == 13 && service.list_installed().len() == 13,
        "incomplete example inventory"
    );
    let editable: Vec<_> = surfaces::EDITABLE.iter().map(|v| v.0).collect();
    let recipes = out.join("profiles");
    fs::create_dir(&recipes)?;
    let mut profiles = Vec::new();
    for (name, file, pack, icons) in [
        ("Mesa", "Mesa", "cinema", false),
        ("Portátil", "Portatil", "bolso", false),
        ("Sofá", "Sofa", "vitrine", true),
    ] {
        let profile = preset(name, pack, icons);
        let path = recipes.join(format!("{file}.irori-profile.json"));
        Review::export(&service, &profile, &editable)?.save_new(&path)?;
        let imported = Review::open(&service, &path, &editable)?;
        ensure!(
            imported.excluded == 0
                && imported
                    .sources
                    .iter()
                    .all(|s| s.available && s.bytes > 0 && s.license.as_deref() == Some("MIT")),
            "incomplete source list for {name}"
        );
        ensure!(
            imported.profile.slots == profile.slots && imported.profile.scenes == profile.scenes,
            "profile changed on import"
        );
        let empty = tempfile::tempdir()?;
        let fallback = Review::open(
            &PacksService::new(empty.path().join("packs")),
            &path,
            &editable,
        )?;
        ensure!(
            !fallback.sources.is_empty() && fallback.sources.iter().all(|s| !s.available),
            "unexpected external source"
        );
        profiles.push(profile);
    }
    let active = &profiles[0];
    let settings = serde_json::json!({"uiLanguage":"pt_BR","iroriUi":{
        "theme":active.theme, "themeName":"", "packSlots":active.slots,
        "packLayout":active.layout,"scenes":active.scenes,"themeProfiles":profiles,
        "profilePolicy":{"active":active.name,"autosave":false}
    }});
    let path = root.join("config");
    fs::create_dir_all(path.join("state"))?;
    fs::write(path.join("state/onboarding-done"), b"")?;
    let data = serde_json::to_vec_pretty(&settings)?;
    let loaded: irori_settings_schema::AppSettings = serde_json::from_slice(&data)?;
    ensure!(
        loaded.ui.theme_profiles == profiles
            && loaded.ui.pack_slots == active.slots
            && loaded.ui.profile_policy.active.as_deref() == Some("Mesa"),
        "settings round trip"
    );
    fs::write(path.join("settings.json"), data)?;
    println!("13 installed examples, three offline profiles, credit and fallback checks passed");
    Ok(())
}
