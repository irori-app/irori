//! Thin CLI shims for `irori pack {new,check,build}` and `irori ext {new,check,build}`.

use std::path::PathBuf;

use anyhow::Result;

use super::flag_value;

fn first_positional(
    args: &[String],
    val_flags: &[&str],
    ctx: &str,
) -> std::result::Result<PathBuf, String> {
    let (mut pos, mut skip) = (None, false);
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if val_flags.contains(&a.as_str()) {
            skip = true;
            continue;
        }
        if a.starts_with('-') {
            return Err(format!("unknown option '{a}'"));
        }
        if pos.replace(PathBuf::from(a)).is_some() {
            return Err(format!("unexpected argument '{a}'"));
        }
    }
    pos.ok_or_else(|| format!("missing path for `{ctx}`"))
}

pub(super) fn run_pack_command(args: &[String]) -> Result<irori_packs::cli::CliOutput> {
    use irori_packs::cli::{
        CliOutput, PackBuildOptions, PackCheckOptions, PackNewOptions, create_starter,
        handle_pack_build, handle_pack_check,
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
            let clean: Vec<_> = rest.iter().filter(|a| *a != "--draft").cloned().collect();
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
                Ok(dir) => create_starter(
                    &PackNewOptions {
                        dir,
                        name: flag_value(&clean, "--name").cloned(),
                        id: flag_value(&clean, "--id").cloned(),
                        author: flag_value(&clean, "--author").cloned(),
                    },
                    profile,
                ),
                Err(m) => err(&m),
            }
        }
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
        _ => err("unknown subcommand (expected: new, check, build)"),
    }
}

pub(super) fn run_ext_command(args: &[String]) -> Result<irori_extensions::dx::ExtCliOutput> {
    irori_extensions::dx::run_ext_cli(args)
}
