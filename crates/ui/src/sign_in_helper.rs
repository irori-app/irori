//! Resolution of the out-of-process `irori-sign-in` helper binary (or
//! self-hosted `--sign-in-window` on macOS and Windows), shared across
//! `feature-manage` (store logins) and `feature-mods` (Nexus companion window).

use std::ffi::OsString;
use std::path::PathBuf;

/// The helper's file name.
const HELPER: &str = if cfg!(windows) {
    "irori-sign-in.exe"
} else {
    "irori-sign-in"
};

/// Irori's first argument for its sign-in mode (`irori_sign_in::SIGN_IN_FLAG`).
const SIGN_IN_FLAG: &str = "--sign-in-window";

/// The program that shows the sign-in or companion browser window.
#[derive(Debug, Clone)]
pub struct Helper {
    pub program: PathBuf,
    /// Arguments before the window's own.
    pub args: &'static [&'static str],
}

impl Helper {
    /// Start this helper binary with `extra_args` appended after [`Self::args`].
    pub fn spawn<I, S>(
        &self,
        extra_args: I,
        pipe_stdin: bool,
    ) -> anyhow::Result<tokio::process::Child>
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        let all_args: Vec<OsString> = self
            .args
            .iter()
            .map(OsString::from)
            .chain(extra_args.into_iter().map(Into::into))
            .collect();
        irori_platform::process_util::spawn_sign_in_helper(&self.program, &all_args, pipe_stdin)
    }
}

/// The helper installed next to Irori or on `PATH`; otherwise, on macOS and
/// Windows, Irori itself (which a plain `cargo run -p irori` leaves without the
/// helper).
pub fn helper() -> Option<Helper> {
    if cfg!(test) {
        return None;
    }
    let exe = std::env::current_exe().ok();
    let beside = exe
        .as_ref()
        .map(|exe| exe.with_file_name(HELPER))
        .filter(|p| p.is_file());
    if let Some(program) = beside.or_else(|| which::which(HELPER).ok()) {
        return Some(Helper { program, args: &[] });
    }
    exe.filter(|_| cfg!(any(target_os = "macos", target_os = "windows")))
        .map(|program| Helper {
            program,
            args: &[SIGN_IN_FLAG],
        })
}
