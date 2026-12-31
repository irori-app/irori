// SPDX-License-Identifier: GPL-3.0-or-later
//! Local Battle.net installation discovery, tag parsing (`locale` and optional
//! `selected_packs`), adoption, and directory import helpers.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use irori_battlenet_api::TargetPlatform;
use irori_battlenet_api::compat;
use irori_battlenet_api::detect::{self, DetectedInstall};
use irori_battlenet_api::wow;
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
/// any extra scan directories configured (e.g. in tests), and existing installed
/// WoW root directories (to detect newly added sibling variant subfolders).
pub(crate) fn discover_local_installs(
    extra_dirs: &[PathBuf],
    wine_prefixes: &[PathBuf],
    scan_host: bool,
    existing_wow_roots: &[(PathBuf, Option<String>)],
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

    for (dir, store_prefix) in existing_wow_roots {
        match detect::detect_install_dir(dir) {
            Ok(found) => {
                for item in found {
                    if wow::is_wow_product(&item.product_code) {
                        push_unique(item, store_prefix.clone());
                    }
                }
            }
            Err(err) => {
                tracing::warn!("scanning WoW root {}: {err}", dir.display());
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
    if let Some(found) = matched {
        let mut rec = record_from_detected(found, None);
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
        ..Default::default()
    };
    let target_platform = match platform {
        InstallPlatform::Mac => TargetPlatform::MacOs,
        _ => TargetPlatform::Windows,
    };
    if wow::is_wow_product(code)
        && let Some(exe) = wow::find_variant_executable(dir, code, target_platform)
    {
        rec.executable = relativize(dir, &exe);
        rec.executable_source = ExecutableSource::Manifest;
        return rec;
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
        let existing_wow_roots: Vec<(PathBuf, Option<String>)> = {
            let state = self.state.read();
            let mut roots: Vec<(PathBuf, Option<String>)> = Vec::new();
            for rec in state.installed.values() {
                if !wow::is_wow_product(&rec.product_code) {
                    continue;
                }
                let dir = PathBuf::from(&rec.install_path);
                if !dir.is_dir() {
                    continue;
                }
                if let Some(slot) = roots.iter_mut().find(|(existing, _)| existing == &dir) {
                    if slot.1.is_none() && rec.store_prefix.is_some() {
                        slot.1 = rec.store_prefix.clone();
                    }
                } else {
                    roots.push((dir, rec.store_prefix.clone()));
                }
            }
            roots
        };

        let discovered = store_helpers::blocking(move || {
            discover_local_installs(&extra_dirs, &wine_prefixes, scan_host, &existing_wow_roots)
        })
        .await?;
        if discovered.is_empty() {
            return Ok(false);
        }

        let to_insert: Vec<(String, InstalledRecord)> = {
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
                        let resolved_exe = found
                            .executable
                            .as_ref()
                            .map(|exe| relativize(&found.install_dir, exe));
                        let needs_exe = !existing.executable_user_chosen
                            && resolved_exe.as_deref().is_some_and(|rel| {
                                existing.executable.is_empty()
                                    || existing.executable_ambiguous
                                    || (wow::is_wow_product(&code)
                                        && existing.executable_source != ExecutableSource::Manifest
                                        && !existing.executable.eq_ignore_ascii_case(rel))
                            });
                        let version_changed =
                            !found.version.is_empty() && existing.version != found.version;
                        let build_changed =
                            !found.build_key.is_empty() && existing.build_key != found.build_key;
                        let cdn_changed =
                            !found.cdn_key.is_empty() && existing.cdn_key != found.cdn_key;
                        if !version_changed
                            && !build_changed
                            && !cdn_changed
                            && !needs_locale
                            && !needs_prefix
                            && !needs_packs
                            && !needs_exe
                        {
                            return None;
                        }
                        let mut updated = existing.clone();
                        if version_changed {
                            updated.version = found.version.clone();
                        }
                        if build_changed {
                            updated.build_key = found.build_key.clone();
                        }
                        if cdn_changed {
                            updated.cdn_key = found.cdn_key.clone();
                        }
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
                        if needs_exe && let Some(rel) = resolved_exe {
                            updated.executable = rel;
                            updated.executable_source = ExecutableSource::Manifest;
                            updated.executable_ambiguous = false;
                        }
                        Some((code, updated))
                    } else {
                        Some((code, record_from_detected(found, prefix.clone())))
                    }
                })
                .collect()
        };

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
}
