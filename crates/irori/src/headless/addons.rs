//! Thin CLI shims for `irori pack {new,check,build}` and `irori ext {new,check,build}`.

use std::path::PathBuf;

use anyhow::Result;

use super::flag_value;

use irori_packs::cli::first_positional;

pub(super) fn run_pack_command(args: &[String]) -> Result<irori_packs::cli::CliOutput> {
    use irori_packs::cli::{
        CliOutput, PackBuildOptions, PackCheckOptions, PackNewOptions, check_with_policy,
        create_code_starter, create_starter, handle_pack_build,
    };
    let err = |m: &str| {
        Ok(CliOutput {
            exit_code: 2,
            stdout: String::new(),
            stderr: format!("irori pack: {m}\n"),
        })
    };
    let Some((sub, rest)) = args.split_first() else {
        return err("expected subcommand: new, check, or build");
    };
    match sub.as_str() {
        "new" => {
            let draft = rest.iter().any(|a| a == "--draft");
            let code = rest.iter().any(|a| a == "--code");
            let clean: Vec<_> = rest
                .iter()
                .filter(|a| *a != "--draft" && *a != "--code")
                .cloned()
                .collect();
            if draft && clean.iter().any(|a| a == "--id") {
                return err("--draft and --id cannot be combined");
            }
            for (i, arg) in clean.iter().enumerate() {
                if matches!(arg.as_str(), "--name" | "--id" | "--author")
                    && clean.get(i + 1).is_none_or(|value| value.starts_with("--"))
                {
                    return err(&format!("missing value for {arg}"));
                }
            }
            let profile = if draft {
                irori_packs::ValidationProfile::LocalDraft
            } else {
                irori_packs::ValidationProfile::HubStrict
            };
            match first_positional(&clean, &["--name", "--id", "--author"], "irori pack new") {
                Ok(dir) => {
                    let opts = PackNewOptions {
                        dir,
                        name: flag_value(&clean, "--name").cloned(),
                        id: flag_value(&clean, "--id").cloned(),
                        author: flag_value(&clean, "--author").cloned(),
                    };
                    if code {
                        create_code_starter(&opts, profile)
                    } else {
                        create_starter(&opts, profile)
                    }
                }
                Err(m) => err(&m),
            }
        }
        "check" => {
            let clean: Vec<String> = rest
                .iter()
                .filter(|a| !matches!(a.as_str(), "--fix" | "--hub" | "--json" | "--strict"))
                .cloned()
                .collect();
            match first_positional(&clean, &[], "irori pack check") {
                Ok(target) => check_with_policy(
                    &PackCheckOptions {
                        target,
                        fix: rest.iter().any(|a| a == "--fix"),
                        hub: rest.iter().any(|a| a == "--hub"),
                        json: rest.iter().any(|a| a == "--json"),
                    },
                    rest.iter().any(|a| a == "--strict"),
                ),
                Err(m) => err(&m),
            }
        }
        "build" => match first_positional(rest, &["--output", "-o"], "irori pack build") {
            Ok(source_dir) => handle_pack_build(&PackBuildOptions {
                source_dir,
                output: flag_value(rest, "--output")
                    .or_else(|| flag_value(rest, "-o"))
                    .map(PathBuf::from),
            }),
            Err(m) => err(&m),
        },
        "submit" | "withdraw" => submission(args, irori_packs::AddonKind::Pack),
        _ => err("unknown subcommand (expected: new, check, build, submit, withdraw)"),
    }
}

pub(super) fn run_ext_command(args: &[String]) -> Result<irori_extensions::dx::ExtCliOutput> {
    #[cfg(feature = "feature-extensions")]
    if let [command, flag, file] = args
        && command == "catalog-check"
        && flag == "--index"
    {
        return check_staged_index(file);
    }
    #[cfg(feature = "feature-extensions")]
    if irori_packs::catalog::rehearsal_enabled() && args == ["catalog-check"] {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(irori_extensions_ui::trial_bar::verify_rehearsal_catalog())?;
        return Ok(irori_extensions::dx::ExtCliOutput {
            exit_code: 0,
            stdout: format!("{result}\n"),
            stderr: String::new(),
        });
    }
    if matches!(
        args.first().map(String::as_str),
        Some("submit" | "withdraw")
    ) {
        let out = submission(args, irori_packs::AddonKind::Extension)?;
        return Ok(irori_extensions::dx::ExtCliOutput {
            exit_code: out.exit_code,
            stdout: out.stdout,
            stderr: out.stderr,
        });
    }
    irori_extensions::dx::run_ext_cli(args)
}

fn submission(
    args: &[String],
    kind: irori_packs::AddonKind,
) -> Result<irori_packs::cli::CliOutput> {
    irori_packs::submission::run(args, kind, irori_extensions::dx::check_submission)
}

/// Passive packaging check. Use only this binary's embedded root, ignoring
/// runtime overrides and old profile watermarks. Never record trust or grants.
#[cfg(feature = "feature-extensions")]
fn check_staged_index(path: &str) -> Result<irori_extensions::dx::ExtCliOutput> {
    use anyhow::{Context as _, ensure};
    use irori_packs::catalog::{
        AddonsTrustState, CATALOG_BASE_URL, MAX_CATALOG_ENVELOPE_BYTES, MAX_ROOT_ENVELOPE_BYTES,
        parse_catalog_envelope_bytes, rehearsal_enabled, verify_catalog_envelope,
    };
    use std::io::Read as _;
    let raw = option_env!("IRORI_ADDONS_ROOT_JSON")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("missing embedded catalog root")?;
    ensure!(
        raw.len() <= MAX_ROOT_ENVELOPE_BYTES,
        "oversized embedded root"
    );
    let trust = AddonsTrustState::from_bootstrap_root(serde_json::from_str(raw)?)?;
    let file = std::fs::File::open(path)?;
    ensure!(
        file.metadata()?.is_file(),
        "expected a regular catalog file"
    );
    let mut bytes = Vec::new();
    file.take(MAX_CATALOG_ENVELOPE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let envelope = parse_catalog_envelope_bytes(&bytes)?;
    let verified =
        verify_catalog_envelope(&trust, &envelope, irori_core::util::unix_now().try_into()?)?;
    let report = serde_json::json!({
        "rehearsal":rehearsal_enabled(), "origin":CATALOG_BASE_URL,
        "bootstrap_sha256":irori_packs::sha256_hex(raw.as_bytes()),
        "index_sha256":irori_packs::sha256_hex(&bytes),
        "seq":verified.payload.seq, "compatible": verified.payload.packs.len(),
    });
    Ok(irori_extensions::dx::ExtCliOutput {
        exit_code: 0,
        stdout: format!("{report}\n"),
        stderr: String::new(),
    })
}
