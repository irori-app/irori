//! The sign-in window: the store's page in a process of its own, which reports
//! what the store's login returned. Irori's window never embeds a web engine.
//! The store window (`crate::store_window`) runs in the same program.
//! The process is the `irori-sign-in` helper or, on macOS and Windows, Irori
//! started in its sign-in mode; on Linux without the helper the dialog uses the
//! browser.

use std::path::PathBuf;
use std::process::Stdio;

use anyhow::{Context as _, Result, bail};
use irori_core::process::CancellationToken;
use tokio::io::AsyncReadExt as _;

/// The helper's file name.
const HELPER: &str = if cfg!(windows) {
    "irori-sign-in.exe"
} else {
    "irori-sign-in"
};
/// The helper's exit status when its window was closed without signing in.
const CLOSED: i32 = 2;

/// How the sign-in window ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum WindowOutcome {
    /// The page returned what the login needs: an address or the page's text.
    SignedIn(String),
    /// The user closed the window.
    Closed,
}

/// Irori's first argument for its sign-in mode (`irori_sign_in::SIGN_IN_FLAG`).
const SIGN_IN_FLAG: &str = "--sign-in-window";
/// The window's first argument for the Microsoft account sign-in
/// (`irori_sign_in::microsoft::MICROSOFT_ACCOUNT_FLAG`).
const MICROSOFT_ACCOUNT_FLAG: &str = "--microsoft-account";
/// The window's first argument for Steam's official web sign-in
/// (`irori_sign_in::steam::STEAM_ACCOUNT_FLAG`).
const STEAM_ACCOUNT_FLAG: &str = "--steam-account";
/// The window's first argument for Game Jolt's official web sign-in
/// (`irori_sign_in::gamejolt::GAMEJOLT_ACCOUNT_FLAG`).
const GAMEJOLT_ACCOUNT_FLAG: &str = "--gamejolt-account";

/// The program that shows the sign-in window.
#[derive(Debug, Clone)]
pub(crate) struct Helper {
    pub(crate) program: PathBuf,
    /// Arguments before the window's own.
    pub(crate) args: &'static [&'static str],
}

/// The helper installed next to Irori or on `PATH`; otherwise, on macOS and
/// Windows, Irori itself (which a plain `cargo run -p irori` leaves without the
/// helper).
pub(crate) fn helper() -> Option<Helper> {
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

/// Options for the generic sign-in window (`irori-sign-in`).
pub(super) struct SignInRequest {
    pub(super) url: String,
    pub(super) capture: String,
    pub(super) capture_url: Option<String>,
    pub(super) title: String,
    pub(super) hint: Option<String>,
    pub(super) after_sign_in: Option<(String, String)>,
}

/// Show `request.url` in the sign-in window until the page yields a match of
/// `request.capture`, the window closes, or `cancel` fires (which closes the
/// window). When `request.capture_url` is set, matches are only accepted on
/// pages under that URL prefix. When `request.hint` is non-empty, the window
/// shows it as a top banner to guide the user. When `request.after_sign_in` is
/// set (`(url, button_label)`), the window also offers a 1-click advance (and
/// auto-advances after Sony auth) to that URL.
pub(super) async fn sign_in(
    helper: Helper,
    request: SignInRequest,
    cancel: CancellationToken,
) -> Result<WindowOutcome> {
    let mut args = vec![
        "--url",
        &request.url,
        "--capture",
        &request.capture,
        "--title",
        &request.title,
    ];
    let capture_url = request
        .capture_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(capture_url) = capture_url {
        args.push("--capture-url");
        args.push(capture_url);
    }
    let hint = request
        .hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(hint) = hint {
        args.push("--hint");
        args.push(hint);
    }
    if let Some((after_url, after_label)) = request.after_sign_in.as_ref() {
        args.push("--after-sign-in");
        args.push(after_url);
        args.push("--after-label");
        args.push(after_label);
    }
    run(helper, &args, cancel).await
}

/// Show Microsoft's sign-in page at `url` in the window's CloudExperienceHost
/// mode until it hands over the account's `DAProperty` JSON, the window
/// closes, or `cancel` fires. `profile` keeps the session's cookies between
/// the sign-in and its approval page.
pub(super) async fn sign_in_microsoft(
    helper: Helper,
    url: String,
    title: String,
    profile: PathBuf,
    cancel: CancellationToken,
) -> Result<WindowOutcome> {
    let profile = profile.to_string_lossy();
    let args = [
        MICROSOFT_ACCOUNT_FLAG,
        "--url",
        &url,
        "--title",
        &title,
        "--profile",
        &profile,
    ];
    run(helper, &args, cancel).await
}

/// Show Steam's official web sign-in page at `url` in the sign-in window until
/// Steam sets its web session cookies, the window closes, or `cancel` fires.
pub(super) async fn sign_in_steam(
    helper: Helper,
    url: String,
    title: String,
    cancel: CancellationToken,
) -> Result<WindowOutcome> {
    let args = [STEAM_ACCOUNT_FLAG, "--url", &url, "--title", &title];
    run(helper, &args, cancel).await
}

/// Show Game Jolt's official web sign-in page at `url` in an incognito sign-in
/// window until `/site-api/web/touch` confirms authentication and its
/// `frontend` cookie is captured, the window closes, or `cancel` fires.
pub(super) async fn sign_in_gamejolt(
    helper: Helper,
    url: String,
    title: String,
    cancel: CancellationToken,
) -> Result<WindowOutcome> {
    let args = [GAMEJOLT_ACCOUNT_FLAG, "--url", &url, "--title", &title];
    run(helper, &args, cancel).await
}

/// Run the window with `args` after the helper's own.
async fn run(helper: Helper, args: &[&str], cancel: CancellationToken) -> Result<WindowOutcome> {
    let mut command = tokio::process::Command::new(&helper.program);
    // `irori-sign-in` is a console program; its output comes through pipes.
    irori_core::process::hide_console(command.as_std_mut());
    let mut child = command
        .args(helper.args)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("starting {}", helper.program.display()))?;
    let mut stdout = child
        .stdout
        .take()
        .context("no output from the sign-in window")?;
    let mut stderr = child
        .stderr
        .take()
        .context("no output from the sign-in window")?;
    let finished = async {
        let (mut out, mut err) = (String::new(), String::new());
        let _ = tokio::join!(
            stdout.read_to_string(&mut out),
            stderr.read_to_string(&mut err)
        );
        let status = child.wait().await?;
        anyhow::Ok((status, out, err))
    };
    // Dropping `finished` drops the child, which kills it.
    let (status, out, err) = tokio::select! {
        result = finished => result?,
        _ = cancel.cancelled() => return Ok(WindowOutcome::Closed),
    };
    match status.code() {
        Some(0) => parse_output(&out).map(WindowOutcome::SignedIn),
        Some(CLOSED) => Ok(WindowOutcome::Closed),
        _ => {
            let reason = err.lines().last().unwrap_or("it stopped unexpectedly");
            bail!("the sign-in window failed: {reason}")
        }
    }
}

/// The text from the helper's `{"text": "..."}` line.
fn parse_output(out: &str) -> Result<String> {
    let line = out
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .context("the sign-in window reported nothing")?;
    let value: serde_json::Value = irori_core::json_store::from_str(line)
        .context("unexpected output from the sign-in window")?;
    value
        .get("text")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .context("unexpected output from the sign-in window")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_output() {
        assert_eq!(
            parse_output("log line\n{\"text\":\"code=abc\"}\n").unwrap(),
            "code=abc"
        );
        assert!(parse_output("").is_err());
        assert!(parse_output("{\"other\":1}").is_err());
    }
}
