//! The sign-in window: the store's page in a process of its own, which reports
//! what the store's login returned. Login capture stays outside the main window.
//! The store window (`crate::store_window`) runs in the same program.
//! The process is the `irori-sign-in` helper or, on macOS and Windows, Irori
//! started in its sign-in mode; on Linux without the helper the dialog uses the
//! browser.

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use tokio::io::AsyncReadExt as _;

pub(crate) use irori_ui::sign_in_helper::{Helper, helper};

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

/// The window's first argument for the Microsoft account sign-in
/// (`irori_sign_in::microsoft::MICROSOFT_ACCOUNT_FLAG`).
const MICROSOFT_ACCOUNT_FLAG: &str = "--microsoft-account";
/// The window's first argument for Steam's official web sign-in
/// (`irori_sign_in::steam::STEAM_ACCOUNT_FLAG`).
const STEAM_ACCOUNT_FLAG: &str = "--steam-account";
/// The window's first argument for Game Jolt's official web sign-in
/// (`irori_sign_in::gamejolt::GAMEJOLT_ACCOUNT_FLAG`).
const GAMEJOLT_ACCOUNT_FLAG: &str = "--gamejolt-account";
/// Hardened extension sign-in mode (`irori-sign-in --extension-auth`).
const EXTENSION_AUTH_FLAG: &str = "--extension-auth";
/// The window's first argument for Battle.net's official web sign-in
/// (`irori_sign_in::battlenet::BATTLENET_ACCOUNT_FLAG`).
const BATTLENET_ACCOUNT_FLAG: &str = "--battlenet-account";
/// The window's first argument for Battle.net login services (auto-login `ST`
/// token capture, `irori_sign_in::battlenet::BATTLENET_SERVICES_FLAG`).
pub(super) const BATTLENET_SERVICES_FLAG: &str = "--battlenet-services";

/// Blizzard's external-challenge login URL used when `force_battlenet_services`
/// overrides a raced web-account `LoginFlow` (matches `irori-store-battlenet`).
pub(super) const BATTLENET_SERVICES_URL: &str =
    "https://us.account.battle.net/login/en/?externalChallenge=login&app=app";

/// Capture regex accepting Battle.net services JSON, cookie JSON, or `ST=...`
/// redirect URLs (matches `irori-store-battlenet`).
pub(super) const BATTLENET_SERVICES_CAPTURE: &str =
    r#"(?s)(\{\s*"st_token"\s*:.*\}|\{\s*"cookies"\s*:\s*\[.*\]\s*\}|ST=[A-Za-z0-9-]{16,128})"#;

/// Instructions shown in browser fallback when `force_battlenet_services`
/// overrides a raced web-account `LoginFlow`.
pub(super) const BATTLENET_SERVICES_INSTRUCTIONS: &str = "Sign in to Battle.net in the sign-in window to authorize auto-login. If using an external browser, copy the redirect URL containing ST=... or the sign-in JSON and paste it here.";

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
    profile: Option<std::sync::Arc<super::Pending>>,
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
    // A named WKWebsiteDataStore belongs to its application. Use the
    // main bundle's existing sign-in mode in a separate process on macOS.
    #[cfg(target_os = "macos")]
    let helper = if profile.is_some() {
        Helper {
            program: std::env::current_exe()?,
            args: &["--sign-in-window"],
        }
    } else {
        helper
    };
    let path;
    if let Some(pending) = &profile {
        path = pending.prepare().await?.to_string_lossy().into_owned();
        args.extend(["--data-dir", &path]);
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

/// Show an extension store's sign-in page inside `irori-sign-in --extension-auth`
/// with a strict `--allow-hosts` list, `--capture-url` origin, and a `0o700`
/// ephemeral `--data-dir` that is always deleted on exit or cancellation.
pub(super) async fn sign_in_extension(
    helper: Helper,
    backend: irori_services::Backend,
    request: SignInRequest,
    allow_hosts: Vec<String>,
    capture_url: String,
    cancel: CancellationToken,
) -> Result<WindowOutcome> {
    let data_dir = backend
        .ext_host
        .create_ephemeral_sign_in_dir(&irori_core::Paths::get().cache)?;
    let data_dir_str = data_dir.to_string_lossy().into_owned();
    let allow_csv = allow_hosts.join(",");
    let mut args = vec![
        EXTENSION_AUTH_FLAG,
        "--data-dir",
        &data_dir_str,
        "--allow-hosts",
        &allow_csv,
        "--capture-url",
        &capture_url,
        "--url",
        &request.url,
        "--capture",
        &request.capture,
        "--title",
        &request.title,
    ];
    let hint = request
        .hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(hint) = hint {
        args.push("--hint");
        args.push(hint);
    }
    let res = run(helper, &args, cancel).await;
    backend
        .ext_host
        .remove_ephemeral_sign_in_dir(&data_dir)
        .await;
    res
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

/// Resolve the `--url` passed to `irori-sign-in --battlenet-services`.
///
/// A `LoginApproval` checkpoint URL always takes precedence. Otherwise, pass
/// `flow_url` when it already targets Blizzard's external-login or challenge
/// flow; omit `--url` if `flow_url` is still the web account OAuth URL so
/// `irori-sign-in --battlenet-services` uses its built-in login URL.
pub(super) fn battlenet_services_url<'a>(
    approval: Option<&'a str>,
    flow_url: &'a str,
) -> Option<&'a str> {
    if let Some(checkpoint) = approval.map(str::trim).filter(|u| !u.is_empty()) {
        return Some(checkpoint);
    }
    let flow = flow_url.trim();
    if flow.contains("externalChallenge=login") || flow.contains("/challenge/") {
        return Some(flow);
    }
    None
}

/// Resolve the URL opened or copied by the browser fallback (`use_browser`,
/// `reopen`, `copy_link`), preferring an active `LoginApproval` checkpoint URL.
pub(super) fn browser_target_url<'a>(approval: Option<&'a str>, flow_url: &'a str) -> &'a str {
    approval
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .unwrap_or(flow_url)
}

/// Override a raced Battle.net web-account `LoginFlow` with the Login Services
/// URL, capture pattern, and instructions when `force_services` is set so
/// browser fallback and clipboard capture accept `ST=...` tokens.
pub(super) fn resolve_battlenet_flow(
    force_services: bool,
    url: String,
    capture: String,
    instructions: String,
) -> (String, String, String) {
    if force_services && !url.contains("externalChallenge=login") && !url.contains("/challenge/") {
        (
            BATTLENET_SERVICES_URL.to_string(),
            BATTLENET_SERVICES_CAPTURE.to_string(),
            BATTLENET_SERVICES_INSTRUCTIONS.to_string(),
        )
    } else {
        (url, capture, instructions)
    }
}

/// Build the argument vector for `irori-sign-in` Battle.net flows.
pub(super) fn battlenet_sign_in_args<'a>(
    services: bool,
    url: Option<&'a str>,
    title: &'a str,
) -> Vec<&'a str> {
    let mut args = vec![if services {
        BATTLENET_SERVICES_FLAG
    } else {
        BATTLENET_ACCOUNT_FLAG
    }];
    if let Some(url) = url.map(str::trim).filter(|u| !u.is_empty()) {
        args.push("--url");
        args.push(url);
    }
    args.push("--title");
    args.push(title);
    args
}

/// Show Battle.net's official sign-in page in an incognito sign-in window.
///
/// When `services` is `false`, launches `--battlenet-account` to capture
/// `account.battle.net` web session cookies. When `services` is `true`,
/// launches `--battlenet-services` (passing `--url` when a checkpoint or
/// explicit external-login URL is given) to capture the `ST` login token.
pub(super) async fn sign_in_battlenet(
    helper: Helper,
    services: bool,
    url: Option<String>,
    title: String,
    cancel: CancellationToken,
) -> Result<WindowOutcome> {
    let args = battlenet_sign_in_args(services, url.as_deref(), &title);
    run(helper, &args, cancel).await
}

/// Run the window with `args` after the helper's own.
async fn run(helper: Helper, args: &[&str], cancel: CancellationToken) -> Result<WindowOutcome> {
    let mut child = helper.spawn(args.iter().copied(), false)?;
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
    let value: serde_json::Value = irori_core_io::json_store::from_str(line)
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

    #[test]
    fn battlenet_args_dispatch_account_vs_services_and_checkpoint() {
        assert_eq!(BATTLENET_SERVICES_FLAG, "--battlenet-services");
        assert_eq!(
            battlenet_sign_in_args(
                false,
                Some("https://account.battle.net/oauth2/authorization/account-settings"),
                "Log in to Battle.net",
            ),
            vec![
                "--battlenet-account",
                "--url",
                "https://account.battle.net/oauth2/authorization/account-settings",
                "--title",
                "Log in to Battle.net",
            ]
        );
        assert_eq!(
            battlenet_sign_in_args(true, None, "Log in to Battle.net"),
            vec!["--battlenet-services", "--title", "Log in to Battle.net"]
        );
        assert_eq!(
            battlenet_sign_in_args(
                true,
                Some("https://us.account.battle.net/login/challenge/abc123"),
                "Log in to Battle.net",
            ),
            vec![
                "--battlenet-services",
                "--url",
                "https://us.account.battle.net/login/challenge/abc123",
                "--title",
                "Log in to Battle.net",
            ]
        );
    }

    #[test]
    fn battlenet_services_url_prefers_checkpoint_and_filters_oauth_url() {
        let oauth = "https://account.battle.net/oauth2/authorization/account-settings";
        let external = "https://us.account.battle.net/login/en/?externalChallenge=login&app=app";
        let checkpoint = "https://us.account.battle.net/login/challenge/verify";

        assert_eq!(battlenet_services_url(None, oauth), None);
        assert_eq!(battlenet_services_url(None, external), Some(external));
        assert_eq!(
            battlenet_services_url(Some(checkpoint), oauth),
            Some(checkpoint)
        );
        assert_eq!(
            battlenet_services_url(Some(checkpoint), external),
            Some(checkpoint)
        );
    }

    #[test]
    fn battlenet_browser_fallback_overrides_raced_flow_and_prefers_checkpoint() {
        let oauth = "https://account.battle.net/oauth2/authorization/account-settings";
        let cookie_cap = r#"(?s)(\{\s*"cookies"\s*:\s*\[.*\]\s*\})"#;
        let cookie_inst = "Copy cookies";

        let (url, cap, inst) =
            resolve_battlenet_flow(true, oauth.into(), cookie_cap.into(), cookie_inst.into());
        assert_eq!(url, BATTLENET_SERVICES_URL);
        assert_eq!(cap, BATTLENET_SERVICES_CAPTURE);
        assert_eq!(inst, BATTLENET_SERVICES_INSTRUCTIONS);
        let re = regex::Regex::new(&cap).expect("services capture compiles");
        assert!(re.is_match("http://localhost:0/?ST=US-0123456789abcdef0123456789"));

        let (unchanged_url, unchanged_cap, unchanged_inst) =
            resolve_battlenet_flow(false, oauth.into(), cookie_cap.into(), cookie_inst.into());
        assert_eq!(unchanged_url, oauth);
        assert_eq!(unchanged_cap, cookie_cap);
        assert_eq!(unchanged_inst, cookie_inst);

        let checkpoint = "https://us.account.battle.net/login/challenge/verify";
        assert_eq!(browser_target_url(None, &url), BATTLENET_SERVICES_URL);
        assert_eq!(browser_target_url(Some("  "), &url), BATTLENET_SERVICES_URL);
        assert_eq!(browser_target_url(Some(checkpoint), &url), checkpoint);
    }
}
