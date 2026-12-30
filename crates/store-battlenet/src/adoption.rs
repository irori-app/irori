// SPDX-License-Identifier: GPL-3.0-or-later
//! Local Battle.net installation discovery, tag parsing (`locale` and optional
//! `selected_packs`), adoption, and directory import helpers.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use irori_battlenet_api::compat;
use irori_battlenet_api::detect::{self, DetectedInstall};
use irori_core::{DetectOptions, ExecutableSource, InstallPlatform};
use irori_core_io::store_helpers;

use crate::install::{install_platform_of, relativize};
use crate::records::InstalledRecord;
use crate::{BattleNetStore, TURNED_OFF};

/// Extract an installed 4-char Blizzard locale (e.g. `"deDE"`, `"ptBR"`) and
/// optional content pack tags (e.g. `["hd"]` or `["d2lod"]`) from a `.build.info`
/// / `product.db` tag string such as `"Windows x86_64 hd? US? deDE speech?:..."`.
pub(crate) fn parse_tags_locale_and_packs(tags: &str) -> (String, Vec<String>, bool) {
    let mut locale = String::new();
    let mut packs: Vec<String> = Vec::new();
    let mut saw_casc_tags = false;

    for raw in tags.split(|c: char| c.is_whitespace() || c == ':') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let optional = token.ends_with('?');
        let plain = token.trim_end_matches('?');
        if plain.is_empty() {
            continue;
        }
        if plain.eq_ignore_ascii_case("classic") {
            continue;
        }
        saw_casc_tags = true;
        if plain.eq_ignore_ascii_case("d2lod") {
            if !packs.iter().any(|p| p == "d2lod") {
                packs.push("d2lod".to_owned());
            }
            continue;
        }
        if locale.is_empty() && is_bnet_locale_token(plain) {
            locale = plain.to_owned();
            continue;
        }
        if optional && !is_non_pack_tag(plain) && !packs.iter().any(|p| p == plain) {
            packs.push(plain.to_owned());
        }
    }

    (locale, packs, saw_casc_tags)
}

fn is_bnet_locale_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    bytes.len() == 4
        && bytes[0].is_ascii_lowercase()
        && bytes[1].is_ascii_lowercase()
        && bytes[2].is_ascii_uppercase()
        && bytes[3].is_ascii_uppercase()
}

fn is_non_pack_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "windows"
            | "win"
            | "osx"
            | "mac"
            | "x86"
            | "x86_64"
            | "arm64"
            | "speech"
            | "text"
            | "us"
            | "eu"
            | "kr"
            | "tw"
            | "cn"
            | "xx"
            | "global"
            | "en"
            | "retail"
            | "classic"
    ) || is_bnet_locale_token(tag)
}

/// Build an [`InstalledRecord`] from a locally discovered [`DetectedInstall`],
/// preserving installed `locale` and optional pack selections from `found.tags`.
pub(crate) fn record_from_detected(
    found: &DetectedInstall,
    store_prefix: Option<String>,
) -> InstalledRecord {
    let platform = install_platform_of(found.platform);
    let size = store_helpers::dir_size(&found.install_dir);
    let (locale, selected_packs, has_casc_tags) = parse_tags_locale_and_packs(&found.tags);
    let custom_packs = has_casc_tags && !found.tags.split_whitespace().any(|t| t == "classic");
    let mut rec = InstalledRecord {
        product_code: found.product_code.to_ascii_lowercase(),
        uid: found.uid.clone(),
        title: found.title.clone(),
        install_path: found.install_dir.to_string_lossy().into_owned(),
        platform,
        version: found.version.clone(),
        build_key: found.build_key.clone(),
        cdn_key: found.cdn_key.clone(),
        region: found.region.clone(),
        locale,
        executable: String::new(),
        launch_arguments: Vec::new(),
        sso_arguments: Vec::new(),
        executable_source: ExecutableSource::Unknown,
        executable_ambiguous: false,
        executable_user_chosen: false,
        size,
        pinned_version: false,
        adopted: true,
        store_prefix,
        selected_packs,
        custom_packs,
    };

    if let Some(exe) = &found.executable {
        rec.executable = relativize(&found.install_dir, exe);
        rec.executable_source = ExecutableSource::Manifest;
    } else if found.install_dir.is_dir() {
        let detected = irori_core_io::exe_detect::detect(
            &found.install_dir,
            &DetectOptions::for_platform(platform).with_title(&found.title),
        );
        if let Some(ref best) = detected.best {
            rec.executable = best.rel_string();
            rec.executable_source = best.source;
            rec.executable_ambiguous = detected.is_ambiguous();
        }
    }
    rec
}

/// Discover local Battle.net installations from host Agent databases, optional
/// Wine/Proton prefixes (supporting both `<prefix>/drive_c` and Proton
/// `<prefix>/pfx/drive_c` while keeping the top-level prefix as `store_prefix`),
/// and any extra scan directories configured (e.g. in tests).
pub(crate) fn discover_local_installs(
    extra_dirs: &[PathBuf],
    wine_prefixes: &[PathBuf],
    scan_host: bool,
) -> Vec<(DetectedInstall, Option<String>)> {
    let mut out: Vec<(DetectedInstall, Option<String>)> = Vec::new();
    let mut push_unique = |item: DetectedInstall, prefix: Option<String>| {
        if !item.install_dir.is_dir() {
            return;
        }
        let code = item.product_code.to_ascii_lowercase();
        if !out
            .iter()
            .any(|(existing, _)| existing.product_code.eq_ignore_ascii_case(&code))
        {
            out.push((item, prefix));
        }
    };

    if scan_host {
        for item in detect::discover_host_installs() {
            push_unique(item, None);
        }
    }

    for prefix in wine_prefixes {
        let prefix_str = prefix.to_string_lossy().into_owned();
        let mut scan_roots = vec![prefix.clone()];
        let proton_pfx = prefix.join("pfx");
        if proton_pfx.is_dir() {
            scan_roots.push(proton_pfx);
        }
        for root in scan_roots {
            match detect::scan_wine_prefix(&root) {
                Ok(found) => {
                    for item in found {
                        push_unique(item, Some(prefix_str.clone()));
                    }
                }
                Err(err) => {
                    tracing::warn!("scanning Wine prefix {}: {err}", root.display());
                }
            }
        }
    }

    for dir in extra_dirs {
        match detect::detect_install_dir(dir) {
            Ok(found) => {
                for item in found {
                    push_unique(item, None);
                }
            }
            Err(err) => {
                tracing::warn!("scanning Battle.net folder {}: {err}", dir.display());
            }
        }
    }

    out
}

/// Build an [`InstalledRecord`] when importing an existing directory on disk.
///
/// Only adopts metadata from a detected product entry that matches `code`
/// (avoiding copying an unrelated flavor's `uid`, `title`, or executable in
/// shared WoW directories).
pub(crate) fn build_imported_record(
    dir: &Path,
    code: &str,
    title: &str,
    platform: InstallPlatform,
) -> InstalledRecord {
    let detected = detect::locate_install_dir(dir).unwrap_or_default();
    let matched = detected
        .iter()
        .find(|d| d.product_code.eq_ignore_ascii_case(code))
        .or_else(|| {
            (detected.len() == 1 && detected[0].product_code.trim().is_empty())
                .then(|| &detected[0])
        });
    let inferred_prefix =
        crate::prefixes::infer_wine_prefix_from_path(dir).map(|p| p.to_string_lossy().into_owned());
    if let Some(found) = matched {
        let store_prefix = crate::prefixes::infer_wine_prefix_from_path(&found.install_dir)
            .map(|p| p.to_string_lossy().into_owned())
            .or(inferred_prefix);
        let mut rec = record_from_detected(found, store_prefix);
        rec.product_code = code.to_owned();
        rec.uid = compat::install_uid(code);
        if (!title.trim().is_empty() && !title.eq_ignore_ascii_case(code))
            || rec.title.trim().is_empty()
        {
            rec.title = title.to_owned();
        }
        return rec;
    }
    let size = store_helpers::dir_size(dir);
    let mut rec = InstalledRecord {
        product_code: code.to_owned(),
        uid: compat::install_uid(code),
        title: title.to_owned(),
        install_path: dir.to_string_lossy().into_owned(),
        platform,
        size,
        adopted: true,
        store_prefix: inferred_prefix,
        ..Default::default()
    };
    if platform == InstallPlatform::Windows
        && let Some(rel) = compat::known_windows_executable(code)
    {
        let candidate =
            irori_battlenet_api::product_config::find_case_insensitive(dir, Path::new(rel));
        if candidate.is_file() {
            rec.executable = relativize(dir, &candidate);
            rec.executable_source = ExecutableSource::Manifest;
            return rec;
        }
    }
    let exe_res = irori_core_io::exe_detect::detect(
        dir,
        &DetectOptions::for_platform(platform).with_title(title),
    );
    if let Some(ref best) = exe_res.best {
        rec.executable = best.rel_string();
        rec.executable_source = best.source;
        rec.executable_ambiguous = exe_res.is_ambiguous();
    }
    rec
}

impl BattleNetStore {
    pub(crate) async fn rescan_local_installs(&self) -> Result<bool> {
        if !self.enabled() {
            return Ok(false);
        }
        let extra_dirs = self.endpoints.extra_scan_dirs.clone();
        let wine_prefixes = self.wine_prefixes_to_scan();
        let scan_host = !self.endpoints.skip_host_scan;

        let discovered = store_helpers::blocking(move || {
            discover_local_installs(&extra_dirs, &wine_prefixes, scan_host)
        })
        .await?;
        if discovered.is_empty() {
            return Ok(false);
        }

        let to_insert = self.merge_discovered(&discovered);

        if to_insert.is_empty() {
            return Ok(false);
        }
        self.update_installed(|map| {
            for (code, rec) in to_insert {
                map.insert(code, rec);
            }
        })
        .await?;
        Ok(true)
    }

    pub(crate) async fn import_product(
        &self,
        app_name: &str,
        path: &Path,
        platform: InstallPlatform,
    ) -> Result<()> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        store_helpers::validate_existing_dir(path)?;
        let code = app_name.to_ascii_lowercase();
        let title = self.state.read().title_for(&code);
        let dir = path.to_path_buf();
        let detect_code = code.clone();
        let detect_title = title.clone();

        let rec = store_helpers::blocking(move || {
            build_imported_record(&dir, &detect_code, &detect_title, platform)
        })
        .await?;

        self.update_installed(|m| {
            m.insert(code, rec);
        })
        .await
    }

    /// Scan a single user-selected or external Wine/Proton prefix for Battle.net
    /// games (`product.db` or classic Diablo II installs) and adopt them.
    pub(crate) async fn adopt_wine_prefix(&self, prefix: &Path) -> Result<usize> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        store_helpers::validate_existing_dir(prefix)?;
        let prefix_list = vec![prefix.to_path_buf()];
        let discovered =
            store_helpers::blocking(move || discover_local_installs(&[], &prefix_list, false))
                .await?;
        if discovered.is_empty() {
            return Ok(0);
        }
        let to_insert = self.merge_discovered(&discovered);
        let count = to_insert.len();
        if count > 0 {
            self.update_installed(|map| {
                for (code, rec) in to_insert {
                    map.insert(code, rec);
                }
            })
            .await?;
        }
        Ok(count)
    }

    fn merge_discovered(
        &self,
        discovered: &[(DetectedInstall, Option<String>)],
    ) -> Vec<(String, InstalledRecord)> {
        let state = self.state.read();
        discovered
            .iter()
            .filter_map(|(found, prefix)| {
                let code = found.product_code.to_ascii_lowercase();
                let found_path = found.install_dir.to_string_lossy();
                if let Some(existing) = state.installed.get(&code) {
                    if existing.install_path != found_path.as_ref() {
                        if existing.adopted && !Path::new(&existing.install_path).is_dir() {
                            let mut moved = record_from_detected(found, prefix.clone());
                            moved.pinned_version = existing.pinned_version;
                            if moved.store_prefix.is_none() {
                                moved.store_prefix = existing.store_prefix.clone();
                            }
                            return Some((code, moved));
                        }
                        return None;
                    }
                    let (parsed_locale, parsed_packs, has_casc_tags) =
                        parse_tags_locale_and_packs(&found.tags);
                    let needs_locale = existing.locale.is_empty() && !parsed_locale.is_empty();
                    let needs_prefix = existing.store_prefix.is_none() && prefix.is_some();
                    let needs_packs = existing.adopted
                        && !existing.custom_packs
                        && has_casc_tags
                        && !found.tags.split_whitespace().any(|t| t == "classic");
                    if existing.version == found.version
                        && existing.build_key == found.build_key
                        && existing.cdn_key == found.cdn_key
                        && !needs_locale
                        && !needs_prefix
                        && !needs_packs
                    {
                        return None;
                    }
                    let mut updated = existing.clone();
                    updated.version = found.version.clone();
                    updated.build_key = found.build_key.clone();
                    updated.cdn_key = found.cdn_key.clone();
                    if needs_prefix {
                        updated.store_prefix = prefix.clone();
                    }
                    if needs_locale {
                        updated.locale = parsed_locale;
                    }
                    if needs_packs {
                        updated.selected_packs = parsed_packs;
                        updated.custom_packs = true;
                    }
                    Some((code, updated))
                } else {
                    Some((code, record_from_detected(found, prefix.clone())))
                }
            })
            .collect()
    }

    /// Hydrate `executable`, `launch_arguments`, and `sso_arguments` from CDN
    /// `product_config` for locally adopted installs that do not yet have them.
    pub(crate) async fn hydrate_adopted_configs(&self) {
        let targets: Vec<(String, InstalledRecord)> = self
            .state
            .read()
            .installed
            .iter()
            .filter(|(code, rec)| {
                rec.adopted
                    && irori_battlenet_api::classic::find(code).is_none()
                    && rec.launch_arguments.is_empty()
                    && rec.sso_arguments.is_empty()
                    && Path::new(&rec.install_path).is_dir()
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if targets.is_empty() {
            return;
        }
        let settings = (self.settings)();
        let client = self.api_http();
        let mut updates: Vec<(String, InstalledRecord)> = Vec::new();
        for (code, mut rec) in targets {
            let target = match rec.platform {
                InstallPlatform::Mac => irori_battlenet_api::TargetPlatform::MacOs,
                _ => irori_battlenet_api::TargetPlatform::Windows,
            };
            let region = irori_battlenet_api::Region::from_code(&rec.region)
                .unwrap_or_else(|| self.region());
            let locale = crate::install::bnet_locale(
                (!rec.locale.is_empty()).then_some(rec.locale.as_str()),
                &settings.ui_language,
            );
            let opts = crate::install::build_install_options(
                &code,
                region,
                target,
                locale,
                PathBuf::from(&rec.install_path),
                &settings,
                &self.endpoints,
            );
            let Ok(cfg) =
                irori_battlenet_api::installer::fetch_product_config(&client, &opts).await
            else {
                continue;
            };
            let mut changed = false;
            if !cfg.sso_arguments.is_empty() && rec.sso_arguments != cfg.sso_arguments {
                rec.sso_arguments = cfg.sso_arguments.clone();
                changed = true;
            }
            let install_dir = Path::new(&rec.install_path);
            if let Some(resolved) = cfg.resolve_launch(install_dir, target) {
                if !resolved.launch_arguments.is_empty()
                    && rec.launch_arguments != resolved.launch_arguments
                {
                    rec.launch_arguments = resolved.launch_arguments;
                    changed = true;
                }
                if !rec.executable_user_chosen && resolved.executable.exists() {
                    let rel = relativize(install_dir, &resolved.executable);
                    if rec.executable != rel || rec.executable_ambiguous {
                        rec.executable = rel;
                        rec.executable_source = ExecutableSource::Manifest;
                        rec.executable_ambiguous = false;
                        changed = true;
                    }
                }
            }
            if changed {
                updates.push((code, rec));
            }
        }
        if !updates.is_empty()
            && let Err(err) = self
                .update_installed(|map| {
                    for (code, rec) in updates {
                        map.insert(code, rec);
                    }
                })
                .await
        {
            tracing::warn!("saving hydrated Battle.net adopted configs failed: {err:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use irori_core::{
        EventBus, HostPlatform, InstallPlatform, LaunchEnvironment, Store as _, WineKind,
        WineLaunch,
    };
    use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext};

    use super::*;
    use crate::credentials::AuthRecord;
    use crate::{Endpoints, Layout};

    #[tokio::test]
    async fn import_infers_prefix_and_missing_helper_falls_back_gracefully() {
        let dir = tempfile::tempdir().expect("tempdir");
        let prefix = dir.path().join("bnet-prefix");
        let wow_dir = prefix.join("drive_c/Games/World of Warcraft");
        let wow_exe = wow_dir.join("_retail_/Wow.exe");
        let fenris_dir = prefix.join("drive_c/Games/Diablo IV");
        let fenris_exe = fenris_dir.join("Diablo IV.exe");
        let client_exe = prefix.join("drive_c/Program Files (x86)/Battle.net/Battle.net.exe");
        for p in [&wow_exe, &fenris_exe] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"MZ").unwrap();
        }

        let app = AppSettings {
            battlenet: true,
            battlenet_services: true,
            ..Default::default()
        };
        let store = BattleNetStore::with_endpoints(
            EventBus::new(),
            Arc::new(move || Arc::new(app.clone())),
            Layout {
                config: dir.path().join("cfg"),
                cache: dir.path().join("cache"),
            },
            Endpoints {
                skip_host_scan: true,
                host_override: Some(HostPlatform::Linux),
                data_dir_override: Some(dir.path().join("data")),
                gamelogin_helper_override: Some(dir.path().join("missing-helper.exe")),
                ..Default::default()
            },
        );
        store
            .import("wow", &wow_dir, InstallPlatform::Windows)
            .await
            .expect("import wow");
        store
            .import("fenris", &fenris_dir, InstallPlatform::Windows)
            .await
            .expect("import fenris");

        let wow_rec = store.record("wow").expect("wow record");
        assert_eq!(
            wow_rec.store_prefix.as_deref(),
            Some(prefix.to_string_lossy().as_ref())
        );
        assert_eq!(wow_rec.executable, "_retail_/Wow.exe");

        store.state.write().auth = Some(AuthRecord {
            account_id: "1".into(),
            display_name: "Test#1".into(),
            region: "us".into(),
            cookies: Vec::new(),
            st_token: Some("US-0123456789abcdef0123456789abcdef-123456789".into()),
        });

        let req = LaunchRequest {
            settings: GameSettings::default(),
            environment: LaunchEnvironment {
                wine: Some(WineLaunch {
                    bin: PathBuf::from("/usr/bin/wine"),
                    build_bin: PathBuf::from("/usr/bin/wine"),
                    prefix: prefix.clone(),
                    kind: WineKind::Wine,
                    uses_umu: false,
                    proton_verb: "waitforexitandrun",
                }),
                ..Default::default()
            },
            option: None,
            extra_args: Vec::new(),
            offline: false,
            skip_version_check: false,
            log_file: dir.path().join("launch.log"),
        };

        let wow_plan = store
            .launch("wow", &req, OpContext::detached())
            .await
            .expect("wow falls back to direct launch");
        assert!(
            wow_plan
                .command
                .args
                .iter()
                .any(|a| a.to_string_lossy().contains("Wow.exe"))
        );

        assert!(
            store
                .launch("fenris", &req, OpContext::detached())
                .await
                .is_err()
        );

        std::fs::create_dir_all(client_exe.parent().unwrap()).unwrap();
        std::fs::write(&client_exe, b"MZ").unwrap();
        let fenris_plan = store
            .launch("fenris", &req, OpContext::detached())
            .await
            .expect("fenris delegates to Battle.net.exe");
        assert!(
            fenris_plan
                .command
                .args
                .iter()
                .any(|a| a.to_string_lossy().contains("--exec=launch Fen"))
        );

        std::fs::remove_file(&client_exe).unwrap();
        let off_app = AppSettings {
            battlenet: true,
            battlenet_services: false,
            ..Default::default()
        };
        let off_store = BattleNetStore::with_endpoints(
            EventBus::new(),
            Arc::new(move || Arc::new(off_app.clone())),
            Layout {
                config: dir.path().join("cfg"),
                cache: dir.path().join("cache"),
            },
            Endpoints {
                skip_host_scan: true,
                host_override: Some(HostPlatform::Linux),
                ..Default::default()
            },
        );
        off_store.init().await.unwrap();
        let err = off_store
            .launch("fenris", &req, OpContext::detached())
            .await
            .expect_err("fenris requires auto-login");
        let typed = crate::AutoLoginRequired::from_error(&err).expect("AutoLoginRequired error");
        assert!(!typed.services_enabled);
        assert_eq!(typed.title, "Diablo IV");
    }
}
