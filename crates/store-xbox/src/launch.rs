//! Unix launch pipeline (`launch_unix`), achievement parsing, version
//! comparison, and helper utilities for [`crate::XboxStore`].

#[cfg(unix)]
use std::collections::BTreeMap;
#[cfg(unix)]
use std::path::Path;

#[cfg(unix)]
use anyhow::{Context as _, Result};
#[cfg(unix)]
use irori_core::cmd_spec::CommandSpec;
#[cfg(unix)]
use irori_core::{LaunchPlan, XboxProblem};
#[cfg(unix)]
use irori_settings_schema::{LaunchRequest, OpContext};

use crate::State;
#[cfg(unix)]
use crate::{
    GameSession, PLAYFAB_RELYING_PARTY, XboxStore, config, install, launch_view, locale,
    registration, service, unavailable,
};

/// One achievement of `ops::achievements` as Irori shows it.
pub(crate) fn achievement(item: &serde_json::Value) -> Option<irori_core::Achievement> {
    let text = |key: &str| item[key].as_str().map(str::to_string);
    let unlocked = item["state"].as_str() == Some("unlocked");
    let icon = text("iconUrl").unwrap_or_default();
    Some(irori_core::Achievement {
        id: text("id")?,
        key: text("id")?,
        visible: unlocked || item["secret"].as_bool() != Some(true),
        name: text("name").unwrap_or_default(),
        description: text("description").unwrap_or_default(),
        image_unlocked: icon.clone(),
        image_locked: icon,
        unlocked_at: if unlocked {
            Some(text("unlockedAt").unwrap_or_default())
        } else {
            None
        },
        points: item["gamerscore"].as_u64().map_or(0, |p| p as u32),
        progress: item["progress"].as_f64().map(|p| (p / 100.0) as f32),
        ..Default::default()
    })
}

/// Whether package version `latest` is newer than `installed` (four
/// numbers; anything unreadable never counts as newer).
pub(crate) fn newer(latest: &str, installed: &str) -> bool {
    fn parse(v: &str) -> Option<[u32; 4]> {
        let numeric = v.split('.').take(4).collect::<Vec<_>>();
        if numeric.len() != 4 {
            return None;
        }
        let mut out = [0; 4];
        for (slot, part) in out.iter_mut().zip(numeric) {
            *slot = part.parse().ok()?;
        }
        Some(out)
    }
    match (parse(latest), parse(installed)) {
        (Some(a), Some(b)) => a > b,
        (Some(_), None) => !installed.is_empty() && latest != installed,
        _ => false,
    }
}

#[cfg(unix)]
impl XboxStore {
    pub(crate) async fn launch_unix(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let record = self.require_record(app_name)?;
        let root = record.root().to_path_buf();
        let title = &record.title;
        anyhow::ensure!(
            root.is_dir(),
            "The files of {title} appear to be deleted (expected at {})",
            root.display()
        );
        let env = &request.environment;
        let wine = env
            .wine
            .as_ref()
            .ok_or_else(|| unavailable(XboxProblem::RuntimeMissing))?;
        let runtime = wine
            .build_bin
            .parent()
            .and_then(irori_runtime::xbox::XboxRuntime::at)
            .ok_or_else(|| unavailable(XboxProblem::RuntimeMissing))?;
        let guard = Self::blocking({
            let root = root.clone();
            move || install::state::launch_guard(&root)
        })
        .await?
        .map_err(|e| anyhow::anyhow!("{e}"))?;

        (ctx.step)("Checking the licence");
        let mut package = tokio::fs::File::open(root.join(install::PACKAGE_FILE))
            .await
            .context("The package metadata is missing. Verify the game's files.")?;
        let xvd = irori_msixvc::xvd::XvdFile::parse(&mut package)
            .await
            .map_err(|e| anyhow::anyhow!("The package metadata is unreadable: {e}"))?;
        let files = install::launch_files_of(&mut package)
            .await
            .map_err(|e| anyhow::anyhow!("The package metadata is unreadable: {e}"))?;
        let offline = request.offline;
        if !offline {
            let _ = self.ensure_device().await;
        }
        let (key, grant) = self
            .content_key(&xvd.content_id().to_string(), offline)
            .await?;

        let exe = match request.settings.target_exe.trim() {
            "" => record.executable.clone(),
            chosen => chosen.to_string(),
        };
        let exe = if exe.is_empty() {
            let root = root.clone();
            Self::blocking(move || config::GameConfig::read(&root))
                .await?
                .and_then(|c| c.executable().map(str::to_string))
                .context(
                    "The package names no program to start. Choose one in the game settings.",
                )?
        } else {
            exe
        };
        (ctx.step)("Preparing the game");
        let view = launch_view::prepare(&root, &xvd, &files, key, &exe).await?;

        let overrides = Self::blocking({
            let (runtime, prefix) = (runtime.clone(), wine.prefix.clone());
            move || runtime.provision_prefix(&prefix)
        })
        .await??;

        let mut vars: BTreeMap<String, String> = env.env.clone();
        vars.extend(runtime.launch_env(&wine.prefix));
        if !overrides.is_empty() {
            let value = irori_runtime::env::add_dll_overrides(
                vars.get("WINEDLLOVERRIDES").map(String::as_str),
                &overrides,
            );
            vars.insert("WINEDLLOVERRIDES".into(), value);
        }
        for stale in [
            "XODUS_OFFLINE_IDENTITY",
            "XODUS_FORCE_OFFLINE",
            "XODUS_ACCOUNT_HASH",
            "XODUS_XSTS_PLAYFAB",
            "XODUS_PACKAGE_LOCALE",
            "WINEUSERLOCALE",
        ] {
            vars.remove(stale);
        }
        vars.extend(locale::environment(
            &request.settings.language,
            &(self.settings)().ui_language,
        ));
        let offline_used = offline || grant.offline_used;
        if offline_used {
            vars.insert("XODUS_FORCE_OFFLINE".into(), "1".into());
        }
        if let Some(mode) = irori_msstore_api::ops::license::offline_identity_mode(
            grant.offline_used,
            grant.lease_stored,
        ) {
            vars.insert("XODUS_OFFLINE_IDENTITY".into(), mode.into());
        }
        let service = if runtime.has_service_bridge() && !offline_used {
            match service::Session::start(self.tokens.clone(), &self.layout.service_dir()).await {
                Ok(session) => {
                    vars.extend(session.env());
                    Some(session)
                }
                Err(e) => {
                    tracing::warn!("Xbox account service unavailable: {e:#}");
                    None
                }
            }
        } else {
            None
        };
        if !offline_used && let Ok(header) = self.xsts(PLAYFAB_RELYING_PARTY).await {
            vars.insert("XODUS_XSTS_PLAYFAB".into(), header);
        }
        if let Some(user) = &self.state.read().store_user {
            vars.insert("XODUS_ACCOUNT_HASH".into(), account_hash(&user.puid));
        }
        let content_roots: Vec<String> = record
            .content
            .values()
            .map(|dir| irori_runtime::xbox::XboxRuntime::windows_path(Path::new(dir)))
            .collect();
        if !content_roots.is_empty() {
            vars.insert("XODUS_CONTENT_ROOTS".into(), content_roots.join(";"));
        }

        // GDK games read their package identity from the prefix's Appx
        // registry; without it the anti-tamper check locks the game.
        if let Err(e) = registration::register_package(
            &runtime,
            &view,
            &wine.prefix,
            &root,
            &root.join(install::PACKAGE_FILE),
            &ctx.cancel,
            ctx.step.as_ref(),
        )
        .await
        {
            if ctx.cancel.is_cancelled() {
                return Err(e);
            }
            tracing::warn!("Xbox package registration failed: {e:#}");
        }

        let mut prefix = wine.exec_prefix();
        let program = prefix.remove(0);
        let entry = view.entry().to_path_buf();
        let cwd = entry
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| view.path().to_path_buf());
        let mut args: Vec<String> =
            irori_core::cmd_spec::split_program_args(true, &request.settings.launcher_args);
        args.extend(request.extra_args.iter().cloned());
        let command = CommandSpec::new(program)
            .args(prefix)
            .arg(irori_runtime::xbox::XboxRuntime::windows_path(&entry))
            .args(args)
            .cwd(cwd)
            .env(
                "STEAM_COMPAT_DATA_PATH",
                wine.prefix.to_string_lossy().into_owned(),
            )
            .envs(vars)
            .env("HEROIC_APP_SOURCE", "xbox")
            .wrapped(&env.wrappers);
        self.sessions.lock().insert(
            app_name.to_string(),
            GameSession {
                _view: view,
                _service: service,
                _guard: guard,
            },
        );
        Ok(LaunchPlan {
            command,
            track_wineserver: true,
            watch: None,
        })
    }
}

/// The country of a locale (`pt_BR` → `BR`, `en_US.UTF-8` → `US`); `None`
/// for a bare language, which is not a Store market.
pub(crate) fn region_of(locale: &str) -> Option<String> {
    let base = locale.split(['.', '@']).next()?;
    let mut parts = base.split(['_', '-']);
    parts.next()?;
    let region = parts.next_back()?;
    (region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| region.to_ascii_uppercase())
}

pub(crate) fn title_id_in(state: &State, app: &str) -> Option<u32> {
    state
        .installed
        .get(app)
        .and_then(|r| r.title_id)
        .or_else(|| state.title_ids.get(app).copied())
}

/// An opaque key naming the account for the runtime's offline identity cache
/// (never the account itself).
pub(crate) fn account_hash(puid: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    "irori-xbox-account".hash(&mut hasher);
    puid.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}
