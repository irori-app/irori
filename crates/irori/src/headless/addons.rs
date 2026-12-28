//! Thin CLI shims for `irori pack {new,check,build}` and `irori ext {new,check,build}`.

use std::path::PathBuf;

use anyhow::Result;

use super::flag_value;

use irori_packs::cli::first_positional;

pub(super) fn run_pack_command(args: &[String]) -> Result<irori_packs::cli::CliOutput> {
    use irori_packs::cli::{
        CliOutput, PackBuildOptions, PackCheckOptions, PackNewOptions, handle_pack_build,
        handle_pack_check, handle_pack_new,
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
        "new" => match first_positional(rest, &["--name", "--id", "--author"], "irori pack new") {
            Ok(dir) => handle_pack_new(&PackNewOptions {
                dir,
                name: flag_value(rest, "--name").cloned(),
                id: flag_value(rest, "--id").cloned(),
                author: flag_value(rest, "--author").cloned(),
            }),
            Err(m) => err(&m),
        },
        "check" => {
            let clean: Vec<String> = rest
                .iter()
                .filter(|a| !matches!(a.as_str(), "--fix" | "--hub" | "--json"))
                .cloned()
                .collect();
            match first_positional(&clean, &[], "irori pack check") {
                Ok(target) => handle_pack_check(&PackCheckOptions {
                    target,
                    fix: rest.iter().any(|a| a == "--fix"),
                    hub: rest.iter().any(|a| a == "--hub"),
                    json: rest.iter().any(|a| a == "--json"),
                }),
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
