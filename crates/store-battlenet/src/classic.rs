// SPDX-License-Identifier: GPL-3.0-or-later
//! Store integration for classic pre-CASC Battle.net games (Diablo II 2000
//! and Lord of Destruction).
//!
//! Fetches CD keys strictly on demand from `account.battle.net/api/classic-games`
//! without ever caching or logging them, runs the async piece downloader and
//! MPQ unpacker/injector, and records `Diablo II.exe` in `InstalledRecord`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_battlenet_api::Error as ApiError;
use irori_battlenet_api::classic::installer::{
    ClassicInstallOptions, download_classic, sanitize_owner, set_up,
};
use irori_battlenet_api::classic::{self, CdKey, Classic};
use irori_battlenet_api::compat;
use irori_core::{
    ExecutableSource, HostPlatform, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallProgress, InstallRequest, Outcome, Runner, SdlOption, UpdateRequest,
};
use irori_core_io::{
    process::{self, RunOptions},
    store_helpers,
};
use irori_settings_schema::{LaunchRequest, OpContext};

use crate::install::{self, ProgressMeter, bnet_locale, ordered_languages};
use crate::records::InstalledRecord;
use crate::{BattleNetStore, autologin, credentials, launch};

/// Resolve a requested UI/game locale to one of Blizzard's 9 supported classic
/// locales, falling back to `"enUS"`.
pub(crate) fn resolve_classic_locale(requested: Option<&str>, fallback: &str) -> String {
    let candidate = bnet_locale(requested, fallback);
    if classic::LOCALES.contains(&candidate.as_str()) {
        candidate
    } else {
        "enUS".to_owned()
    }
}

/// Whether `sdl` tags select `expansion` (matching either its product code
/// `"d2lod"` or legacy code `"D2XP"`).
fn selects_expansion(sdl: &[String], expansion: &Classic) -> bool {
    sdl.iter().any(|tag| {
        let trimmed = tag.trim();
        trimmed.eq_ignore_ascii_case(expansion.product)
            || trimmed.eq_ignore_ascii_case(expansion.code)
    })
}

impl BattleNetStore {
    /// Build [`InstallInfo`] for a classic pre-CASC game (`d2`), exposing the
    /// 9 classic locales, disk-space estimate, and `Lord of Destruction`
    /// (`d2lod`) as an optional SDL component default-selected when owned.
    pub(crate) fn classic_install_info(
        &self,
        game: &'static Classic,
        query: &InstallInfoQuery,
    ) -> InstallInfo {
        let settings = (self.settings)();
        let locale = resolve_classic_locale(query.language.as_deref(), &settings.ui_language);
        let supported: Vec<String> = classic::LOCALES.iter().map(|s| (*s).to_owned()).collect();
        let languages = ordered_languages(&locale, &supported);

        let expansion = classic::expansion_of(game.product);
        let owns_expansion =
            expansion.is_some_and(|exp| self.state.read().owns_classic(exp.product));

        let sdl: Vec<SdlOption> = expansion
            .into_iter()
            .map(|exp| SdlOption {
                id: exp.product.to_owned(),
                name: exp.title.to_owned(),
                tags: vec![exp.product.to_owned()],
                mandatory: false,
                default_selected: owns_expansion,
            })
            .collect();

        let total_space = game.space.saturating_add(if owns_expansion {
            expansion.map_or(0, |exp| exp.space)
        } else {
            0
        });

        InstallInfo {
            app_name: game.product.to_owned(),
            title: game.title.to_owned(),
            platform: InstallPlatform::Windows,
            download_size: total_space / 2,
            disk_size: total_space,
            version: None,
            languages,
            sdl,
            is_native: self.host() == HostPlatform::Windows,
            ..Default::default()
        }
    }

    /// Install a classic pre-CASC game (`d2`, optionally with `d2lod`).
    pub(crate) async fn install_classic(
        &self,
        game: &'static Classic,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if ctx.cancel.is_cancelled() {
            return Ok(Outcome::Abort);
        }
        let settings = (self.settings)();
        let locale = resolve_classic_locale(request.language.as_deref(), &settings.ui_language);
        let expansion =
            classic::expansion_of(game.product).filter(|exp| selects_expansion(&request.sdl, exp));
        let install_dir = store_helpers::resolve_install_dir(
            request,
            &Runner::BattleNet,
            game.title,
            game.product,
            &settings,
        );
        self.run_classic_install(game, expansion, locale, install_dir, ctx)
            .await
    }

    /// Repair or update a classic pre-CASC game using its existing install path,
    /// locale, and expansion selection.
    pub(crate) async fn repair_classic(
        &self,
        game: &'static Classic,
        rec: &InstalledRecord,
        request: Option<&UpdateRequest>,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if ctx.cancel.is_cancelled() {
            return Ok(Outcome::Abort);
        }
        let settings = (self.settings)();
        let fallback_locale = if rec.locale.is_empty() {
            settings.ui_language.as_str()
        } else {
            rec.locale.as_str()
        };
        let locale =
            resolve_classic_locale(request.and_then(|r| r.language.as_deref()), fallback_locale);
        let install_dir = PathBuf::from(&rec.install_path);
        let expansion = classic::expansion_of(game.product).filter(|exp| {
            selects_expansion(&rec.selected_packs, exp) || exp.version_in(&install_dir).is_some()
        });
        self.run_classic_install(game, expansion, locale, install_dir, ctx)
            .await
    }

    async fn run_classic_install(
        &self,
        game: &'static Classic,
        expansion: Option<&'static Classic>,
        locale: String,
        install_dir: PathBuf,
        ctx: OpContext,
    ) -> Result<Outcome> {
        (ctx.step)("Fetching classic CD key from Battle.net account");
        let (base_key, exp_key, owner) = self.fetch_classic_keys(game, expansion).await?;

        let settings = (self.settings)();
        let mut opts =
            ClassicInstallOptions::new(game, expansion.is_some(), locale.clone(), &install_dir);
        if settings.max_workers > 0 {
            opts.max_concurrency = (settings.max_workers as usize).clamp(1, 32);
        }
        opts.legacy_base_url = self.endpoints.legacy_base.clone();

        let cancel_flag = Arc::new(AtomicBool::new(false));
        let cancel_token = ctx.cancel.clone();
        let cancel_flag_task = Arc::clone(&cancel_flag);
        let watcher = tokio::spawn(async move {
            cancel_token.cancelled().await;
            cancel_flag_task.store(true, Ordering::SeqCst);
        });

        let progress_sink = Arc::clone(&ctx.progress);
        let step_sink = Arc::clone(&ctx.step);
        let meter = Arc::new(ProgressMeter::new());
        let dl_client = self.download_http();
        let dl_res = download_classic(&dl_client, &opts, Some(&cancel_flag), move |p| {
            install::forward_progress(p, &meter, &progress_sink, &step_sink);
        })
        .await;
        watcher.abort();

        let summary = match dl_res {
            Ok(summary) => summary,
            Err(ApiError::Cancelled) => return Ok(Outcome::Abort),
            Err(_) if ctx.cancel.is_cancelled() => return Ok(Outcome::Abort),
            Err(err) => {
                return Err(anyhow::Error::new(err)).with_context(|| {
                    format!("Could not download classic installer for {}", game.title)
                });
            }
        };

        if ctx.cancel.is_cancelled() {
            return Ok(Outcome::Abort);
        }

        (ctx.step)("Unpacking classic MPQ archives");
        let staged = summary.staged;
        let unpack_dir = install_dir.clone();
        let exp_product = expansion.map(|e| e.product);
        store_helpers::blocking_try(move || {
            for target in staged {
                let key_for_target = if Some(target.product) == exp_product {
                    exp_key.as_ref().with_context(|| {
                        format!(
                            "Missing Battle.net CD key for {}. Check {}",
                            target.title,
                            classic::KEYS_PAGE
                        )
                    })?
                } else {
                    &base_key
                };
                set_up(target, &unpack_dir, key_for_target, &owner).map_err(|err| {
                    anyhow::Error::new(err).context(format!(
                        "Could not unpack classic archive for {}",
                        target.title
                    ))
                })?;
            }
            Ok(())
        })
        .await?;

        let dir_for_meta = install_dir.clone();
        let (size, version, exe_rel) = store_helpers::blocking(move || {
            let size = store_helpers::dir_size(&dir_for_meta);
            let version = game.version_in(&dir_for_meta).unwrap_or_default();
            let exe = classic::file_in(&dir_for_meta, classic::PROGRAM)
                .map(|p| install::relativize(&dir_for_meta, &p))
                .unwrap_or_else(|| classic::PROGRAM.to_owned());
            (size, version, exe)
        })
        .await?;

        let selected_packs = expansion
            .map(|exp| vec![exp.product.to_owned()])
            .unwrap_or_default();
        let previous = self.record(game.product);
        let rec = build_classic_record(
            game,
            &install_dir,
            ClassicInstallMeta {
                version,
                locale,
                exe_rel,
                size,
                selected_packs,
            },
            previous.as_ref(),
        );
        let code = game.product.to_owned();
        self.update_installed(|m| {
            m.insert(code, rec);
        })
        .await?;

        (ctx.progress)(InstallProgress {
            percent: Some(100.0),
            ..Default::default()
        });
        Ok(Outcome::Done)
    }

    async fn fetch_classic_keys(
        &self,
        game: &'static Classic,
        expansion: Option<&'static Classic>,
    ) -> Result<(CdKey, Option<CdKey>, String)> {
        let auth_gen = self.current_auth_generation();
        let mut auth = match self.state.read().auth.clone() {
            Some(a)
                if !a.cookies.is_empty() || (self.services_enabled() && a.has_valid_st_token()) =>
            {
                a
            }
            _ => bail!(
                "Installing {} requires signing in to Battle.net with a registered classic CD key. \
                 Verify your key at {} and sign in under Stores -> Battle.net.",
                game.title,
                classic::KEYS_PAGE
            ),
        };

        if auth.cookies.is_empty() {
            let st_for_renew = self
                .services_enabled()
                .then_some(auth.st_token.as_deref())
                .flatten();
            match self.renew_web_cookies(st_for_renew, &auth.cookies).await? {
                Some(fresh) => {
                    auth.cookies = credentials::merge_cookies(&auth.cookies, fresh);
                    self.persist_renewed_cookies(&auth, auth_gen).await;
                }
                None => bail!(
                    "Installing {} requires signing in to Battle.net with a registered classic CD key. \
                     Verify your key at {} and sign in under Stores -> Battle.net.",
                    game.title,
                    classic::KEYS_PAGE
                ),
            }
        }

        let client = self.account_client();
        let base_key = match client.classic_cd_key(&auth.cookies, game).await {
            Ok(key) => key,
            Err(ApiError::SessionExpired) => {
                let st_for_renew = self
                    .services_enabled()
                    .then_some(auth.st_token.as_deref())
                    .flatten();
                if let Some(fresh) = self.renew_web_cookies(st_for_renew, &auth.cookies).await? {
                    auth.cookies = credentials::merge_cookies(&auth.cookies, fresh);
                    self.persist_renewed_cookies(&auth, auth_gen).await;
                    client
                        .classic_cd_key(&auth.cookies, game)
                        .await
                        .map_err(credentials::map_api_error)
                        .with_context(|| {
                            format!("Could not read Battle.net CD key for {}", game.title)
                        })?
                } else {
                    return Err(credentials::map_api_error(ApiError::SessionExpired)).with_context(
                        || format!("Could not read Battle.net CD key for {}", game.title),
                    );
                }
            }
            Err(err) => {
                return Err(credentials::map_api_error(err)).with_context(|| {
                    format!("Could not read Battle.net CD key for {}", game.title)
                });
            }
        }
        .with_context(|| {
            format!(
                "No classic CD key for {} was found on your Battle.net account. \
                 Register or view your key at {}.",
                game.title,
                classic::KEYS_PAGE
            )
        })?;

        let exp_key = match expansion {
            Some(exp) => {
                let key = client
                    .classic_cd_key(&auth.cookies, exp)
                    .await
                    .map_err(credentials::map_api_error)
                    .with_context(|| format!("Could not read Battle.net CD key for {}", exp.title))?
                    .with_context(|| {
                        format!(
                            "No classic CD key for {} was found on your Battle.net account. \
                             Register or view your key at {}, or uncheck {} before installing.",
                            exp.title,
                            classic::KEYS_PAGE,
                            exp.title
                        )
                    })?;
                Some(key)
            }
            None => None,
        };

        let owner = sanitize_owner(&auth.display_name);
        Ok((base_key, exp_key, owner))
    }

    async fn persist_renewed_cookies(&self, auth: &credentials::AuthRecord, auth_gen: u64) {
        let _guard = self.files_lock.lock().await;
        if self.current_auth_generation() != auth_gen {
            return;
        }
        let Some(mut current) = self.state.read().auth.clone() else {
            return;
        };
        current.cookies = auth.cookies.clone();
        if !self.services_enabled() {
            current.st_token = None;
        }
        let auth_path = self.layout.auth_file();
        let saved = current.clone();
        if let Err(err) =
            store_helpers::blocking_try(move || credentials::save_auth(&auth_path, &saved)).await
        {
            tracing::warn!("saving renewed Battle.net cookies failed: {err:#}");
            return;
        }
        self.state.write().auth = Some(current);
    }

    /// Ensure Diablo II's `InstallPath`, `GamePath`, and `VideoConfig` registry
    /// entries are written in the target Wine/Proton prefix (or Windows HKCU)
    /// before launching `Diablo II.exe`.
    pub(crate) async fn ensure_classic_registered(
        &self,
        rec: &InstalledRecord,
        request: &LaunchRequest,
        host: HostPlatform,
    ) -> Result<()> {
        let install_dir = PathBuf::from(&rec.install_path);
        let exe_path = rec
            .executable_path()
            .unwrap_or_else(|| install_dir.join(classic::PROGRAM));
        let uses_wine = launch::needs_wine_for_host(
            host,
            rec.platform,
            &exe_path,
            request.environment.without_wine,
        );

        if uses_wine {
            let Some(wine) = request.environment.wine.as_ref() else {
                return Ok(());
            };
            if !wine.bin.is_file() || !wine.prefix.is_dir() {
                return Ok(());
            }
            let prefix_check = wine.prefix.clone();
            let dir_check = install_dir.clone();
            let already =
                store_helpers::blocking(move || is_prefix_registered(&prefix_check, &dir_check))
                    .await?;
            if already {
                return Ok(());
            }

            let reg_text = registration_reg(&install_dir, true);
            let data_dir = self.data_dir.clone();
            let reg_file =
                store_helpers::blocking_try(move || write_reg_utf16(&data_dir, &reg_text)).await?;
            let win_reg = autologin::format_windows_path(&reg_file, true);
            let cmd = launch::build_wine_command(
                &rec.title,
                Path::new("regedit.exe"),
                vec!["/S".to_owned(), win_reg],
                install_dir,
                &request.environment,
            )?;
            let cmd = launch::finalize_command(cmd, &request.environment);
            let run_res = process::run(&cmd, RunOptions::default()).await;
            store_helpers::remove_file_quietly(&reg_file);
            match run_res {
                Ok(out) if out.success() => {}
                Ok(out) => {
                    tracing::warn!(
                        "Diablo II regedit /S exited with {:?}: {}",
                        out.code,
                        out.stderr.trim()
                    );
                }
                Err(err) => {
                    tracing::warn!("running Diablo II regedit /S failed: {err:#}");
                }
            }
            return Ok(());
        }

        #[cfg(windows)]
        if host == HostPlatform::Windows {
            let reg_text = registration_reg(&install_dir, false);
            let data_dir = self.data_dir.clone();
            let reg_file =
                store_helpers::blocking_try(move || write_reg_utf16(&data_dir, &reg_text)).await?;
            let cmd = process::CommandSpec::new("regedit.exe")
                .args(["/S", &reg_file.to_string_lossy()])
                .cwd(install_dir);
            let run_res = process::run(&cmd, RunOptions::default()).await;
            store_helpers::remove_file_quietly(&reg_file);
            if let Err(err) = run_res {
                tracing::warn!("importing Diablo II registry keys on Windows failed: {err:#}");
            }
        }
        Ok(())
    }
}

/// Build the Windows Registry Editor 5.00 document that Diablo II's installer
/// writes: `InstallPath`, `GamePath`, and Direct3D `VideoConfig`.
pub(crate) fn registration_reg(install_dir: &Path, uses_wine: bool) -> String {
    let raw = autologin::format_windows_path(install_dir, uses_wine);
    let trimmed = raw.trim_end_matches('\\');
    let escaped = trimmed.replace('\\', "\\\\").replace('"', "\\\"");
    let mut text = String::from("Windows Registry Editor Version 5.00\r\n");
    for hive in [
        "HKEY_LOCAL_MACHINE\\Software\\Wow6432Node",
        "HKEY_CURRENT_USER\\Software",
    ] {
        let key = format!("{hive}\\{}", classic::REGISTRY_KEY);
        text.push_str(&format!(
            "\r\n[{key}]\r\n\"{}\"=\"{escaped}\\\\\"\r\n\"GamePath\"=\"{escaped}\\\\{}\"\r\n",
            classic::REGISTRY_VALUE,
            classic::PROGRAM,
        ));
    }
    text.push_str(&format!(
        "\r\n[HKEY_CURRENT_USER\\Software\\{}\\VideoConfig]\r\n",
        classic::REGISTRY_KEY
    ));
    for (name, value) in [
        ("DeviceDDraw", 0u32),
        ("DirectDrawDevice0", 1),
        ("dwFlags", 667),
        ("Render", 1),
    ] {
        text.push_str(&format!("\"{name}\"=dword:{value:08x}\r\n"));
    }
    text.push_str("\"DeviceName\"=\"\"\r\n");
    text
}

/// Whether `prefix`'s Wine registry (`<prefix>/user.reg` or `<prefix>/pfx/user.reg`)
/// already registers Diablo II at `install_dir` with `VideoConfig`.
pub(crate) fn is_prefix_registered(prefix: &Path, install_dir: &Path) -> bool {
    let reg_file = [prefix.join("user.reg"), prefix.join("pfx").join("user.reg")]
        .into_iter()
        .find(|p| p.is_file());
    let Some(reg_file) = reg_file else {
        return false;
    };
    let Ok(text) = fs::read_to_string(&reg_file) else {
        return false;
    };
    let wanted_win = autologin::format_windows_path(install_dir, true);
    let wanted_canon = fs::canonicalize(install_dir).ok();
    let expected_section = format!(
        "[Software\\\\{}]",
        classic::REGISTRY_KEY.replace('\\', "\\\\")
    )
    .to_ascii_lowercase();
    let expected_video = format!(
        "[Software\\\\{}\\\\VideoConfig]",
        classic::REGISTRY_KEY.replace('\\', "\\\\")
    )
    .to_ascii_lowercase();

    let mut in_main = false;
    let mut in_video = false;
    let mut path_matches = false;
    let mut has_video = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            let header = line
                .split_once(']')
                .map_or(line, |(head, _)| head)
                .to_ascii_lowercase()
                + "]";
            in_main = header == expected_section;
            in_video = header == expected_video;
            continue;
        }
        if in_main
            && let Some(val) = parse_reg_string_value(line, classic::REGISTRY_VALUE)
            && wine_install_path_matches(prefix, &val, &wanted_win, wanted_canon.as_deref())
        {
            path_matches = true;
        }
        if in_video && line.to_ascii_lowercase().starts_with("\"render\"=dword:") {
            has_video = true;
        }
    }
    path_matches && has_video
}

fn parse_reg_string_value(line: &str, name: &str) -> Option<String> {
    let (lhs, rhs) = line.split_once('=')?;
    let lhs = lhs.trim();
    if !lhs
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .is_some_and(|k| k.eq_ignore_ascii_case(name))
    {
        return None;
    }
    let rhs = rhs.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(rhs.len());
    let mut chars = rhs.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

fn wine_install_path_matches(
    prefix: &Path,
    reg_value: &str,
    wanted_win: &str,
    wanted_canon: Option<&Path>,
) -> bool {
    let norm = |s: &str| {
        s.trim()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    if norm(reg_value) == norm(wanted_win) {
        return true;
    }
    let Some(wanted_canon) = wanted_canon else {
        return false;
    };
    let unix_path = resolve_wine_reg_path(prefix, reg_value);
    unix_path
        .and_then(|p| fs::canonicalize(p).ok())
        .is_some_and(|canon| canon == wanted_canon)
}

fn resolve_wine_reg_path(prefix: &Path, raw: &str) -> Option<PathBuf> {
    let normalized = raw.trim().replace('\\', "/");
    let mut chars = normalized.chars();
    let letter = chars.next()?;
    if chars.next()? != ':' || !letter.is_ascii_alphabetic() {
        return None;
    }
    let rest = chars.as_str().trim_start_matches('/').trim_end_matches('/');
    if letter.eq_ignore_ascii_case(&'z') {
        return Some(PathBuf::from(format!("/{rest}")));
    }
    if letter.eq_ignore_ascii_case(&'c') {
        let pfx_c = prefix.join("pfx").join("drive_c");
        let base = if pfx_c.is_dir() {
            pfx_c
        } else {
            prefix.join("drive_c")
        };
        return Some(base.join(rest));
    }
    None
}

fn write_reg_utf16(data_dir: &Path, content: &str) -> Result<PathBuf> {
    let dir = autologin::launch_dir(data_dir);
    fs::create_dir_all(&dir)
        .with_context(|| format!("creating Battle.net launch directory {}", dir.display()))?;
    let path = dir.join(format!("diablo2-{}.reg", std::process::id()));
    let bytes: Vec<u8> = std::iter::once(0xfeffu16)
        .chain(content.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

struct ClassicInstallMeta {
    version: String,
    locale: String,
    exe_rel: String,
    size: u64,
    selected_packs: Vec<String>,
}

fn build_classic_record(
    game: &'static Classic,
    install_dir: &Path,
    meta: ClassicInstallMeta,
    previous: Option<&InstalledRecord>,
) -> InstalledRecord {
    InstalledRecord {
        product_code: game.product.to_owned(),
        uid: compat::install_uid(game.product),
        title: game.title.to_owned(),
        install_path: install_dir.to_string_lossy().into_owned(),
        platform: InstallPlatform::Windows,
        version: meta.version,
        build_key: String::new(),
        cdn_key: String::new(),
        region: String::new(),
        locale: meta.locale,
        executable: meta.exe_rel,
        launch_arguments: Vec::new(),
        sso_arguments: Vec::new(),
        executable_source: ExecutableSource::Manifest,
        executable_ambiguous: false,
        executable_user_chosen: false,
        size: meta.size,
        pinned_version: previous.is_some_and(|p| p.pinned_version),
        adopted: false,
        store_prefix: previous.and_then(|p| p.store_prefix.clone()),
        selected_packs: meta.selected_packs,
        custom_packs: true,
    }
}
