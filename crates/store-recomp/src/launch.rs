//! Launch command builder for installed PC recompilations across Linux,
//! macOS, and Windows (native or via Wine/Proton/CrossOver/GPTK).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{
    ExecutableChoiceRequired, LaunchOption, LaunchPlan, WineKind,
    cmd_spec::{CommandSpec, split_program_args},
};
use irori_recomp_api::{FileMode, Manifest};
use irori_settings_schema::LaunchRequest;

use crate::byod::RecompFilesMissing;
use crate::extract::ensure_executable;
use crate::manifest_runtime;
use crate::records::{ByodState, InstalledRecord, LinkKind};

/// Returned by the launch builder when no executable could be
/// auto-detected (or the saved executable disappeared), so the UI can present
/// a one-time executable picker.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("No program to start was found in {title}")]
pub struct RecompExecutableMissing {
    pub app_name: String,
    pub title: String,
}

impl RecompExecutableMissing {
    pub fn of(err: &anyhow::Error) -> Option<&Self> {
        err.chain().find_map(|e| e.downcast_ref::<Self>())
    }
}

/// Build a [`LaunchPlan`] for an installed recompilation.
pub fn build_plan(
    app_name: &str,
    record: &InstalledRecord,
    app_data_dir: &Path,
    request: &LaunchRequest,
) -> Result<LaunchPlan> {
    let title = &record.title;
    let install = Path::new(&record.install_path);
    if !install.is_dir() {
        bail!(
            "The files of {title} appear to be deleted (expected at {})",
            install.display()
        );
    }

    let manifest = manifest_runtime::load_manifest(install);
    check_byod_ready(app_name, record, install, manifest.as_ref())?;

    let mut arg_lines = vec![request.settings.launcher_args.as_str()];
    let mut exe_override = None;
    match &request.option {
        Some(LaunchOption::Basic { parameters, .. }) => arg_lines.push(parameters),
        Some(LaunchOption::AltExe { executable }) if !executable.is_empty() => {
            exe_override = Some(executable.clone());
        }
        _ => {}
    }
    let target = request.settings.target_exe.trim();
    if exe_override.is_none() && !target.is_empty() {
        exe_override = Some(target.to_string());
    }

    if exe_override.is_none() && record.executable_ambiguous && !record.executable_user_chosen {
        return Err(ExecutableChoiceRequired::ambiguous(title).into());
    }

    let mut exe = match &exe_override {
        Some(e) => record.resolve(e),
        None => match record.executable_path() {
            Some(path) => path,
            None => {
                return Err(anyhow::Error::new(RecompExecutableMissing {
                    app_name: app_name.to_string(),
                    title: title.clone(),
                }));
            }
        },
    };
    if !exe.exists() {
        if exe_override.is_none() {
            return Err(anyhow::Error::new(RecompExecutableMissing {
                app_name: app_name.to_string(),
                title: title.clone(),
            }));
        }
        bail!("The program of {title} was not found at {}", exe.display());
    }

    // On macOS, launch the inner CFBundleExecutable of `.app` bundles so Irori
    // tracks process exit, logs, and playtime cleanly.
    if exe.is_dir()
        && exe
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    {
        exe = irori_core::platform::bundle_executable(&exe)?;
    }

    let cwd = exe.parent().unwrap_or(install).to_path_buf();
    let windows_exe = exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("bat"));
    let uses_wine = !request.environment.without_wine
        && (record.platform.needs_wine() || (windows_exe && !cfg!(windows)));

    let _ = std::fs::create_dir_all(app_data_dir);

    let mut args: Vec<String> = Vec::new();
    let mut manifest_env: Vec<(String, String)> = Vec::new();
    let mut extra_env: Vec<(String, String)> = Vec::new();
    let mut consumed_inputs: HashSet<String> = HashSet::new();

    if let Some(m) = manifest.as_ref() {
        let ctx = ManifestExpandCtx {
            manifest: m,
            record,
            install,
            app_data_dir,
            uses_wine,
        };
        expand_manifest_start(&ctx, &mut args, &mut manifest_env, &mut consumed_inputs);
    }

    append_unconsumed_inputs(
        record,
        install,
        manifest.as_ref(),
        uses_wine,
        &consumed_inputs,
        &mut args,
        &mut extra_env,
    );

    args.extend(
        arg_lines
            .iter()
            .flat_map(|line| split_program_args(uses_wine, line)),
    );
    args.extend(request.extra_args.iter().cloned());

    let env = &request.environment;
    let mut command = if uses_wine {
        let wine = env.wine.as_ref().with_context(|| {
            format!("{title} is a Windows build, but no Wine or Proton version is configured")
        })?;
        let mut prefix = wine.exec_prefix();
        let program = prefix.remove(0);
        let prefix_dir = wine.prefix.to_string_lossy().into_owned();
        let command = CommandSpec::new(program)
            .args(prefix)
            .arg(exe.as_os_str())
            .args(args)
            .cwd(cwd);
        if wine.kind == WineKind::Proton {
            command.env("STEAM_COMPAT_DATA_PATH", prefix_dir)
        } else {
            command.env("WINEPREFIX", prefix_dir)
        }
    } else {
        ensure_executable(&exe);
        CommandSpec::new(&exe).args(args).cwd(cwd)
    };

    let data_value = format_path_for_target(app_data_dir, uses_wine);
    command = command
        .envs(manifest_env)
        .envs(env.env.iter().map(|(k, v)| (k.clone(), v.clone())))
        .envs(extra_env)
        .env("RECOMPLAUNCHER", "1")
        .env("RECOMPLAUNCHER_DATA", data_value)
        .env("HEROIC_APP_SOURCE", "recomp")
        .wrapped(&env.wrappers);

    Ok(LaunchPlan {
        command,
        track_wineserver: uses_wine || record.needs_handoff(),
        watch: None,
    })
}

fn check_byod_ready(
    app_name: &str,
    record: &InstalledRecord,
    install: &Path,
    manifest: Option<&Manifest>,
) -> Result<()> {
    let mut missing = match &record.byod {
        ByodState::Pending => true,
        ByodState::Linked {
            source,
            relative_target,
            link_kind,
        } => match link_kind {
            LinkKind::ExternalPlaced => match relative_target.as_deref() {
                Some(rel) => !install.join(rel).exists() && !Path::new(source).exists(),
                None => false,
            },
            LinkKind::Copy | LinkKind::HardLink => {
                !Path::new(source).exists()
                    && !relative_target
                        .as_deref()
                        .is_some_and(|rel| install.join(rel).exists())
            }
            LinkKind::FlagOrEnv | LinkKind::Symlink | LinkKind::Junction => {
                !Path::new(source).exists()
            }
        },
        ByodState::NotNeeded => false,
    };

    if !missing && let Some(m) = manifest {
        for id in m.referenced_input_ids() {
            let required = m
                .inputs
                .get(&id)
                .is_none_or(irori_recomp_api::ManifestInput::is_required);
            if required && resolve_raw_input_path(&id, record, install, Some(m)).is_none() {
                missing = true;
                break;
            }
        }
        if !missing {
            for (id, input) in &m.inputs {
                let has_flag_or_env = input.flag.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || input.env.as_deref().is_some_and(|s| !s.trim().is_empty());
                if input.is_required()
                    && has_flag_or_env
                    && resolve_raw_input_path(id, record, install, Some(m)).is_none()
                {
                    missing = true;
                    break;
                }
            }
        }
    }

    if missing {
        let req = record
            .requirement_text()
            .or_else(|| {
                manifest
                    .and_then(Manifest::primary_input)
                    .and_then(|(_, input)| input.display_label())
            })
            .unwrap_or("Your own legally obtained copy of the original game")
            .to_string();
        return Err(anyhow::Error::new(RecompFilesMissing {
            app_name: app_name.to_string(),
            title: record.title.clone(),
            requirement: req,
        }));
    }
    Ok(())
}

fn resolve_raw_input_path(
    id: &str,
    record: &InstalledRecord,
    install: &Path,
    manifest: Option<&Manifest>,
) -> Option<PathBuf> {
    if let Some(raw) = record
        .input_paths
        .get(id)
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let p = Path::new(raw);
        if p.exists() {
            return Some(p.to_path_buf());
        }
    }
    if let ByodState::Linked {
        source,
        relative_target,
        ..
    } = &record.byod
    {
        let primary = manifest_runtime::primary_input_id(manifest);
        let matches_primary =
            id == primary || id == "game" || manifest.is_none_or(|m| m.inputs.len() <= 1);
        if matches_primary {
            let src = Path::new(source);
            if src.exists() {
                return Some(src.to_path_buf());
            }
            if let Some(rel) = relative_target.as_deref() {
                let placed = install.join(rel);
                if placed.exists() {
                    return Some(placed);
                }
            }
        }
    }
    None
}

fn format_input_for_launch(
    id: &str,
    record: &InstalledRecord,
    install: &Path,
    manifest: Option<&Manifest>,
    uses_wine: bool,
) -> Option<String> {
    let raw = resolve_raw_input_path(id, record, install, manifest)?;
    let allowed_exts = manifest
        .and_then(|m| m.inputs.get(id))
        .map(irori_recomp_api::ManifestInput::all_extensions)
        .unwrap_or_default();
    let resolved = manifest_runtime::resolve_cue_to_bin(&raw, &allowed_exts);
    Some(format_path_for_target(&resolved, uses_wine))
}

struct ManifestExpandCtx<'a> {
    manifest: &'a Manifest,
    record: &'a InstalledRecord,
    install: &'a Path,
    app_data_dir: &'a Path,
    uses_wine: bool,
}

fn expand_manifest_start(
    ctx: &ManifestExpandCtx<'_>,
    args_out: &mut Vec<String>,
    env_out: &mut Vec<(String, String)>,
    consumed_inputs: &mut HashSet<String>,
) {
    let Some(start) = &ctx.manifest.start else {
        return;
    };
    let install_str = format_path_for_target(ctx.install, ctx.uses_wine);
    let data_str = format_path_for_target(ctx.app_data_dir, ctx.uses_wine);

    let mut manifest_args: Vec<String> = Vec::new();
    for tpl in &start.args {
        match expand_template(
            tpl,
            &install_str,
            &data_str,
            |id| {
                format_input_for_launch(
                    id,
                    ctx.record,
                    ctx.install,
                    Some(ctx.manifest),
                    ctx.uses_wine,
                )
            },
            consumed_inputs,
        ) {
            Some(expanded) => manifest_args.push(expanded),
            None => {
                if is_standalone_input_placeholder(tpl)
                    && manifest_args
                        .last()
                        .is_some_and(|prev| is_standalone_option_flag(prev))
                {
                    manifest_args.pop();
                }
            }
        }
    }
    args_out.extend(manifest_args);

    for (key, val_tpl) in &start.env {
        let trimmed_key = key.trim();
        if trimmed_key.is_empty() || trimmed_key.contains(['=', '\0']) {
            continue;
        }
        if let Some(expanded) = expand_template(
            val_tpl,
            &install_str,
            &data_str,
            |id| {
                format_input_for_launch(
                    id,
                    ctx.record,
                    ctx.install,
                    Some(ctx.manifest),
                    ctx.uses_wine,
                )
            },
            consumed_inputs,
        ) {
            env_out.push((trimmed_key.to_owned(), expanded));
        }
    }
}

fn expand_template(
    template: &str,
    install_str: &str,
    data_str: &str,
    mut resolve_input: impl FnMut(&str) -> Option<String>,
    consumed_inputs: &mut HashSet<String>,
) -> Option<String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(rest.get(..open).unwrap_or_default());
        let after_open = rest.get(open + 1..).unwrap_or_default();
        let Some(close) = after_open.find('}') else {
            out.push('{');
            out.push_str(after_open);
            return Some(out);
        };
        let token = after_open.get(..close).unwrap_or_default();
        match token {
            "install" => out.push_str(install_str),
            "data" => out.push_str(data_str),
            _ if token.starts_with("input:") => {
                let id = token.strip_prefix("input:").unwrap_or_default().trim();
                if id.is_empty() {
                    out.push('{');
                    out.push_str(token);
                    out.push('}');
                } else {
                    let value = resolve_input(id)?;
                    consumed_inputs.insert(id.to_owned());
                    out.push_str(&value);
                }
            }
            _ => {
                out.push('{');
                out.push_str(token);
                out.push('}');
            }
        }
        rest = after_open.get(close + 1..).unwrap_or_default();
    }
    out.push_str(rest);
    Some(out)
}

fn is_standalone_input_placeholder(tpl: &str) -> bool {
    let trimmed = tpl.trim();
    trimmed
        .strip_prefix("{input:")
        .and_then(|s| s.strip_suffix('}'))
        .is_some_and(|id| !id.trim().is_empty() && !id.contains(['{', '}']))
}

fn is_standalone_option_flag(arg: &str) -> bool {
    arg.starts_with('-') && arg != "--" && !arg.contains('=')
}

fn append_unconsumed_inputs(
    record: &InstalledRecord,
    install: &Path,
    manifest: Option<&Manifest>,
    uses_wine: bool,
    consumed_inputs: &HashSet<String>,
    args: &mut Vec<String>,
    extra_env: &mut Vec<(String, String)>,
) {
    let mut handled_primary = false;
    let primary_id = manifest_runtime::primary_input_id(manifest);

    if let Some(m) = manifest {
        for (id, input) in &m.inputs {
            if consumed_inputs.contains(id) {
                if id == &primary_id {
                    handled_primary = true;
                }
                continue;
            }
            let flag = input
                .flag
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let env_var = input
                .env
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if flag.is_none() && env_var.is_none() {
                continue;
            }
            let Some(formatted) = format_input_for_launch(id, record, install, Some(m), uses_wine)
            else {
                continue;
            };
            if let Some(f) = flag {
                args.push(f.to_owned());
                args.push(formatted.clone());
            }
            if let Some(var) = env_var
                && !var.contains(['=', '\0'])
            {
                extra_env.push((var.to_owned(), formatted));
            }
            if id == &primary_id {
                handled_primary = true;
            }
        }
    }

    if !handled_primary
        && !consumed_inputs.contains(&primary_id)
        && let Some(files) = record.boot.as_ref().and_then(|b| b.files.as_ref())
        && matches!(files.how, FileMode::Flag | FileMode::Env)
        && let Some(formatted) =
            format_input_for_launch(&primary_id, record, install, manifest, uses_wine)
    {
        match files.how {
            FileMode::Flag => {
                if let Some(flag) = files.flag.as_deref().filter(|s| !s.trim().is_empty()) {
                    args.push(flag.to_string());
                }
                args.push(formatted);
            }
            FileMode::Env => {
                if let Some(var) = files.env.as_deref().filter(|s| !s.trim().is_empty()) {
                    extra_env.push((var.to_string(), formatted));
                }
            }
            _ => {}
        }
    }
}

/// Convert a host path to a Windows `Z:\...` path when running inside Wine/Proton
/// on Unix; keep native paths unchanged otherwise.
pub fn format_path_for_target(path: &Path, uses_wine: bool) -> String {
    let raw = path.to_string_lossy();
    if uses_wine && !cfg!(windows) {
        format!("Z:{}", raw.replace('/', "\\"))
    } else {
        raw.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{InstallPlatform, LaunchEnvironment};
    use irori_recomp_api::{BootFiles, BootSpec};
    use irori_settings_schema::GameSettings;

    fn req_with_args(launcher_args: &str, env: Vec<(String, String)>) -> LaunchRequest {
        LaunchRequest {
            settings: GameSettings {
                launcher_args: launcher_args.to_owned(),
                ..Default::default()
            },
            environment: LaunchEnvironment {
                env: env.into_iter().collect(),
                ..Default::default()
            },
            option: None,
            extra_args: Vec::new(),
            offline: false,
            skip_version_check: false,
            log_file: PathBuf::new(),
        }
    }

    #[test]
    fn expands_manifest_start_args_env_cue_to_bin_and_omits_optional_paired_flags() {
        let tmp = tempfile::tempdir().unwrap();
        let install = tmp.path().join("silent-hill");
        let data_dir = tmp.path().join("data");
        let roms = tmp.path().join("roms-{data}");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&roms).unwrap();
        std::fs::write(install.join("SilentHillPC"), b"\x7fELF").unwrap();

        let cue = roms.join("Silent Hill (USA).cue");
        let bin = roms.join("Silent Hill (USA).bin");
        std::fs::write(&bin, b"DISC").unwrap();
        std::fs::write(
            &cue,
            "FILE \"Silent Hill (USA).bin\" BINARY\n  TRACK 01 MODE2/2352\n",
        )
        .unwrap();

        std::fs::write(
            install.join("recomplauncher.json"),
            serde_json::json!({
                "inputs": [
                    { "id": "game", "formats": [{ "type": "file" }] },
                    { "id": "bios", "optional": true, "formats": [{ "type": "file" }] },
                    { "id": "patch", "optional": true, "formats": [{ "type": "file" }] }
                ],
                "start": {
                    "program": "SilentHillPC",
                    "args": [
                        "--game={input:game}",
                        "--bios", "{input:bios}",
                        "--patch={input:patch}",
                        "--install", "{install}"
                    ],
                    "env": {
                        "SH_DATA": "{data}",
                        "USER_OVERRIDABLE": "from_manifest",
                        "OPTIONAL_BIOS": "{input:bios}"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let rec = InstalledRecord {
            installed: true,
            title: "Silent Hill Decomp".into(),
            platform: InstallPlatform::Linux,
            install_path: install.to_string_lossy().into_owned(),
            executable: "SilentHillPC".into(),
            boot: Some(BootSpec {
                files: Some(BootFiles {
                    how: FileMode::Flag,
                    flag: Some("--game".into()),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            byod: ByodState::Linked {
                source: cue.to_string_lossy().into_owned(),
                relative_target: None,
                link_kind: LinkKind::FlagOrEnv,
            },
            ..Default::default()
        };

        let req = req_with_args(
            "--fullscreen",
            vec![("USER_OVERRIDABLE".into(), "from_user".into())],
        );
        let plan = build_plan("silent-hill-decomp", &rec, &data_dir, &req).unwrap();

        let got_args: Vec<String> = plan
            .command
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        // Notice:
        // - `{input:game}` resolved `.cue` -> `.bin` and did NOT re-expand `{data}` in `roms-{data}`
        // - Paired `["--bios", "{input:bios}"]` and combined `"--patch={input:patch}"` were both cleanly omitted
        // - `boot.files.flag` did NOT duplicate `--game`
        // - User `--fullscreen` follows manifest args
        assert_eq!(
            got_args,
            vec![
                format!("--game={}", bin.display()),
                "--install".to_owned(),
                install.to_string_lossy().into_owned(),
                "--fullscreen".to_owned(),
            ]
        );
        assert_eq!(
            plan.command.env.get("SH_DATA").map(String::as_str),
            Some(data_dir.to_string_lossy().as_ref())
        );
        assert_eq!(
            plan.command.env.get("USER_OVERRIDABLE").map(String::as_str),
            Some("from_user")
        );
        assert!(!plan.command.env.contains_key("OPTIONAL_BIOS"));
    }

    #[test]
    fn missing_required_manifest_input_returns_recomp_files_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let install = tmp.path().join("sh");
        let data_dir = tmp.path().join("data");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::write(install.join("SilentHillPC"), b"\x7fELF").unwrap();
        std::fs::write(
            install.join("recomplauncher.json"),
            r#"{"inputs":[{"id":"game","label":"Silent Hill disc","formats":[{"type":"file"}]}],"start":{"args":["--game={input:game}"]}}"#,
        )
        .unwrap();

        // Even a legacy 1.7.1 record with `byod: NotNeeded` refuses to launch without the input.
        let rec = InstalledRecord {
            installed: true,
            title: "Silent Hill Decomp".into(),
            platform: InstallPlatform::Linux,
            install_path: install.to_string_lossy().into_owned(),
            executable: "SilentHillPC".into(),
            byod: ByodState::NotNeeded,
            ..Default::default()
        };
        let err = build_plan(
            "silent-hill-decomp",
            &rec,
            &data_dir,
            &req_with_args("", vec![]),
        )
        .unwrap_err();
        let missing = RecompFilesMissing::of(&err).expect("RecompFilesMissing error");
        assert_eq!(missing.requirement, "Silent Hill disc");
    }
}
