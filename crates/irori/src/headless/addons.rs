//! Thin CLI shims for `irori pack {new,check,build}` and `irori ext {new,check,build}`.

use std::path::PathBuf;
use std::str::FromStr as _;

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
        _ => err("unknown subcommand (expected: new, check, build)"),
    }
}

pub(super) fn run_ext_command(args: &[String]) -> Result<irori_extensions::dx::ExtCliOutput> {
    use irori_extensions::dx::{
        ExtCliOutput, ExtensionKind, handle_ext_build_to, handle_ext_check, handle_ext_new,
    };
    let err = |m: &str| {
        Ok(ExtCliOutput {
            exit_code: 2,
            stdout: String::new(),
            stderr: format!("irori ext: {m}\n"),
        })
    };
    let Some((sub, rest)) = args.split_first() else {
        return err("expected subcommand: new, check, or build");
    };
    match sub.as_str() {
        "new" => match first_positional(rest, &["--kind"], "irori ext new") {
            Ok(dir) => {
                let kind = match flag_value(rest, "--kind") {
                    Some(raw) => match ExtensionKind::from_str(raw) {
                        Ok(k) => k,
                        Err(e) => return err(&format!("{e:#}")),
                    },
                    None => ExtensionKind::default(),
                };
                handle_ext_new(&dir, kind)
            }
            Err(m) => err(&m),
        },
        "check" => {
            let clean: Vec<String> = rest
                .iter()
                .filter(|a| !matches!(a.as_str(), "--hub" | "--json"))
                .cloned()
                .collect();
            match first_positional(&clean, &[], "irori ext check") {
                Ok(target) => handle_ext_check(
                    &target,
                    rest.iter().any(|a| a == "--hub"),
                    rest.iter().any(|a| a == "--json"),
                ),
                Err(m) => err(&m),
            }
        }
        "build" => match first_positional(rest, &["--output", "-o"], "irori ext build") {
            Ok(dir) => {
                let out = flag_value(rest, "--output")
                    .or_else(|| flag_value(rest, "-o"))
                    .map(PathBuf::from);
                handle_ext_build_to(&dir, out.as_deref())
            }
            Err(m) => err(&m),
        },
        _ => err("unknown subcommand (expected: new, check, build)"),
    }
}
