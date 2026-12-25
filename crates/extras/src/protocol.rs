//! `irori://` and `heroic://` URLs, and the `--launch <runner>/<app>` command
//! line form, parsed into a typed [`ProtocolAction`].
//!
//! Accepted forms (both schemes):
//! - `launch/<app>` and `launch/<runner>/<app>` (path segments are
//!   percent-decoded)
//! - `launch?appName=<app>&runner=<runner>[&arg=a&arg=b][&altExe=/abs][&gui=false]`
//!   (also `launch/?…`)
//! - `install/<runner>/<app>` and `install?appName=…&runner=…`
//! - `addon/<id>` (`irori://` only; opens preview and explicit consent flow,
//!   never silently installs)
//! - `ping[?…]`
//!
//! Runner names accept Heroic's ids plus `epic` / `amazon`. An unknown runner
//! is dropped (the caller then searches every store), like Heroic.

use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use irori_core::{GameId, Runner};
use url::Url;

use crate::util;

/// URL scheme a request arrived with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Irori,
    Heroic,
}

impl Scheme {
    pub fn prefix(self) -> &'static str {
        match self {
            Scheme::Irori => "irori://",
            Scheme::Heroic => "heroic://",
        }
    }
}

/// A game launch requested from outside the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchUrl {
    /// `None` when the URL named no (known) runner: search all stores.
    pub runner: Option<Runner>,
    pub app_name: String,
    /// Extra game arguments (`arg=` parameters, in order).
    pub args: Vec<String>,
    /// Alternative executable; only absolute paths are kept.
    pub alt_exe: Option<PathBuf>,
    /// `gui=false|0|no`: keep the main window hidden for this launch.
    pub no_gui: bool,
}

impl LaunchUrl {
    /// The game ID when the runner is known.
    pub fn game_id(&self) -> Option<GameId> {
        self.runner
            .as_ref()
            .map(|r| GameId::new(r.clone(), self.app_name.as_str()))
    }
}

/// What opening an `irori://addon/<id>` deep link asks the UI to do.
///
/// Deep links never trigger silent installation: they only navigate to the
/// addon's preview and explicit user consent flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddonLinkIntent {
    PreviewAndConsent,
}

/// A validated `irori://addon/<id>` preview/consent navigation intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonPreviewRequest {
    pub addon_id: String,
    pub intent: AddonLinkIntent,
}

/// Validate a pack or addon ID (matching `irori_packs::is_valid_pack_id`).
///
/// Rejects empty IDs, lengths over 96 bytes, leading/trailing dots, `..`
/// traversal, uppercase ASCII, path separators, whitespace, and invalid chars.
pub fn is_valid_pack_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && !id.starts_with('.')
        && !id.ends_with('.')
        && !id.contains("..")
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        })
}

/// What a protocol URL asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolAction {
    /// Launch (or offer to install, when not installed) a game.
    Launch(LaunchUrl),
    /// Open the install dialog of a game.
    Install {
        runner: Option<Runner>,
        app_name: String,
    },
    /// Open preview and explicit user consent for a community addon (`irori://addon/<id>`).
    /// Never triggers silent installation.
    AddonPreview(AddonPreviewRequest),
    /// Liveness check; only logged. Carries the query parameters.
    Ping { params: Vec<(String, String)> },
    /// Anything else (ignored by the caller).
    Unknown { action: String },
}

/// A parsed protocol request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolRequest {
    pub scheme: Scheme,
    pub action: ProtocolAction,
}

impl ProtocolRequest {
    /// Whether the main window should stay hidden: launches with `gui=false`,
    /// or any launch when `hide_window_on_protocol_launch` is set.
    pub fn hides_window(&self, hide_window_on_protocol_launch: bool) -> bool {
        match &self.action {
            ProtocolAction::Launch(l) => l.no_gui || hide_window_on_protocol_launch,
            _ => false,
        }
    }
}

/// `irori://launch/<runner>/<app>` for a game (app name percent-encoded).
pub fn launch_url(id: &GameId) -> String {
    format!(
        "irori://launch/{}/{}",
        id.runner.id(),
        util::encode_component(&id.app_name)
    )
}

/// `irori://addon/<id>` preview/consent link after validating `addon_id`.
pub fn addon_preview_url(addon_id: &str) -> Result<String> {
    if !is_valid_pack_id(addon_id) {
        bail!("invalid addon id for deep link: {addon_id}");
    }
    Ok(format!("irori://addon/{addon_id}"))
}

/// Parse an `irori://` or `heroic://` URL.
pub fn parse(input: &str) -> Result<ProtocolRequest> {
    let trimmed = input.trim();
    let scheme = if starts_with_ci(trimmed, "irori://") {
        Scheme::Irori
    } else if starts_with_ci(trimmed, "heroic://") {
        Scheme::Heroic
    } else {
        bail!("not an irori:// or heroic:// link: {trimmed}");
    };
    let url = Url::parse(trimmed).map_err(|e| anyhow!("invalid link {trimmed}: {e}"))?;
    let action_name = url.host_str().unwrap_or("").to_ascii_lowercase();
    let segments: Vec<String> = url
        .path()
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| util::decode_component(s).unwrap_or_else(|| s.to_string()))
        .collect();
    let query: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let param = |name: &str| {
        query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };

    let target = || -> (Option<Runner>, String) {
        if let Some((app, runner)) = segments.split_last() {
            return (runner.last().and_then(|r| Runner::from_id(r)), app.clone());
        }
        (
            param("runner").and_then(|r| Runner::from_id(&r)),
            param("appName").unwrap_or_default(),
        )
    };

    let action = match action_name.as_str() {
        "launch" => {
            let (runner, app_name) = target();
            if app_name.is_empty() {
                bail!("No appName in protocol URL");
            }
            let args = query
                .iter()
                .filter(|(k, _)| k == "arg")
                .map(|(_, v)| v.clone())
                .collect();
            let alt_exe = param("altExe")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute());
            let no_gui = param("gui").is_some_and(|g| matches!(g.as_str(), "false" | "0" | "no"));
            ProtocolAction::Launch(LaunchUrl {
                runner,
                app_name,
                args,
                alt_exe,
                no_gui,
            })
        }
        "install" => {
            let (runner, app_name) = target();
            if app_name.is_empty() {
                bail!("No appName in protocol URL");
            }
            ProtocolAction::Install { runner, app_name }
        }
        "addon" => {
            if scheme != Scheme::Irori {
                bail!("addon deep links require the irori:// scheme");
            }
            let addon_id = parse_addon_id(trimmed, &segments)?;
            ProtocolAction::AddonPreview(AddonPreviewRequest {
                addon_id,
                intent: AddonLinkIntent::PreviewAndConsent,
            })
        }
        "ping" => ProtocolAction::Ping { params: query },
        other => ProtocolAction::Unknown {
            action: other.to_string(),
        },
    };
    Ok(ProtocolRequest { scheme, action })
}

/// Parse the value of `--launch`: `<runner>/<app>` or a bare `<app>`.
pub fn parse_launch_target(value: &str) -> Option<LaunchUrl> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if starts_with_ci(value, "irori://") || starts_with_ci(value, "heroic://") {
        return match parse(value).ok()?.action {
            ProtocolAction::Launch(l) => Some(l),
            _ => None,
        };
    }
    let (runner, app) = match value.split_once('/') {
        Some((r, app)) if Runner::from_id(r).is_some() => (Runner::from_id(r), app),
        _ => (None, value),
    };
    (!app.is_empty()).then(|| LaunchUrl {
        runner,
        app_name: app.to_string(),
        args: Vec::new(),
        alt_exe: None,
        no_gui: false,
    })
}

/// Find a request in a command line: the first `irori://`/`heroic://`
/// argument, or `--launch <target>` / `--launch=<target>`.
pub fn find_in_args<I, S>(args: I) -> Option<ProtocolRequest>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let arg = arg.as_ref();
        if starts_with_ci(arg, "irori://") || starts_with_ci(arg, "heroic://") {
            match parse(arg) {
                Ok(req) => return Some(req),
                Err(e) => {
                    tracing::warn!("ignoring link argument: {e:#}");
                    continue;
                }
            }
        }
        let target = if arg == "--launch" {
            iter.next().map(|v| v.as_ref().to_string())
        } else {
            arg.strip_prefix("--launch=").map(str::to_string)
        };
        if let Some(target) = target {
            return parse_launch_target(&target).map(|l| ProtocolRequest {
                scheme: Scheme::Irori,
                action: ProtocolAction::Launch(l),
            });
        }
    }
    None
}

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

/// Extract and strictly validate `<id>` from `irori://addon/<id>`.
///
/// Inspects both the raw path before URL dot-segment normalization (so inputs
/// like `irori://addon/foo/../community.ok` cannot bypass traversal checks)
/// and the decoded path segment against [`is_valid_pack_id`].
fn parse_addon_id(raw_url: &str, decoded_segments: &[String]) -> Result<String> {
    let after_scheme = raw_url
        .get("irori://".len()..)
        .ok_or_else(|| anyhow!("missing irori:// scheme in addon link"))?;
    let before_query = after_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or(after_scheme);
    let raw_path = before_query
        .split_once('/')
        .map(|(_, path)| path)
        .unwrap_or("");
    let raw_lower = raw_path.to_ascii_lowercase();
    if raw_path.is_empty()
        || raw_path.contains("..")
        || raw_path.contains('\\')
        || raw_lower.contains("%2e")
        || raw_lower.contains("%2f")
        || raw_lower.contains("%5c")
    {
        bail!("invalid addon id path in deep link");
    }
    if raw_path.split('/').filter(|s| !s.is_empty()).count() != 1 || decoded_segments.len() != 1 {
        bail!("addon deep link must contain exactly one pack id segment");
    }
    let Some(id) = decoded_segments.first() else {
        bail!("missing addon id in protocol URL");
    };
    if !is_valid_pack_id(id) {
        bail!("invalid addon id `{id}` in protocol URL");
    }
    Ok(id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(url: &str) -> LaunchUrl {
        match parse(url).unwrap().action {
            ProtocolAction::Launch(l) => l,
            other => panic!("not a launch: {other:?}"),
        }
    }

    #[test]
    fn heroic_query_form() {
        let l = launch("heroic://launch?appName=Fortnite&runner=legendary");
        assert_eq!(l.runner, Some(Runner::Legendary));
        assert_eq!(l.app_name, "Fortnite");
        assert!(!l.no_gui);
        let l = launch("heroic://launch/?appName=a%20b&runner=gog&arg=-x&arg=y+z&gui=0");
        assert_eq!(l.app_name, "a b");
        assert_eq!(l.runner, Some(Runner::Gog));
        assert_eq!(l.args, ["-x", "y z"]);
        assert!(l.no_gui);
    }

    #[test]
    fn path_forms() {
        let l = launch("irori://launch/gog/1423049311");
        assert_eq!(l.game_id(), Some(GameId::new(Runner::Gog, "1423049311")));
        let l = launch("heroic://launch/Fortnite");
        assert_eq!((l.runner, l.app_name.as_str()), (None, "Fortnite"));
        let l = launch("irori://launch/sideload/my%20app");
        assert_eq!(l.app_name, "my app");
        let l = launch("irori://Launch/zoom/42");
        assert_eq!(l.runner, Some(Runner::Zoom));
        let l = launch("irori://launch/steam/620");
        assert_eq!(l.game_id(), Some(GameId::new(Runner::Steam, "620")));
        let l = launch("heroic://launch/uplay/42");
        assert_eq!(l.runner, None);
    }

    #[test]
    fn alt_exe_and_errors() {
        let (url, path) = if cfg!(windows) {
            (
                "heroic://launch?appName=x&altExe=C%3A%5CGames%5Cgame.exe",
                r"C:\Games\game.exe",
            )
        } else {
            (
                "heroic://launch?appName=x&altExe=%2Fopt%2Fgame.exe",
                "/opt/game.exe",
            )
        };
        assert_eq!(launch(url).alt_exe, Some(PathBuf::from(path)));
        let l = launch("heroic://launch?appName=x&altExe=relative.exe");
        assert_eq!(l.alt_exe, None);
        assert!(parse("heroic://launch").is_err());
        assert!(parse("heroic://launch?runner=gog").is_err());
        assert!(parse("https://launch/x").is_err());
    }

    #[test]
    fn other_actions() {
        assert_eq!(
            parse("heroic://ping?a=1").unwrap().action,
            ProtocolAction::Ping {
                params: vec![("a".into(), "1".into())]
            }
        );
        assert_eq!(
            parse("irori://install/nile/amzn1.adg.product.x")
                .unwrap()
                .action,
            ProtocolAction::Install {
                runner: Some(Runner::Nile),
                app_name: "amzn1.adg.product.x".into()
            }
        );
        assert_eq!(
            parse("irori://foo").unwrap().action,
            ProtocolAction::Unknown {
                action: "foo".into()
            }
        );
        let r = parse("heroic://ping").unwrap();
        assert_eq!(r.scheme, Scheme::Heroic);
        assert!(!r.hides_window(true));
    }

    #[test]
    fn launch_url_roundtrip() {
        let id = GameId::new(Runner::Sideload, "a b/c");
        let url = launch_url(&id);
        assert_eq!(url, "irori://launch/sideload/a%20b%2Fc");
        assert_eq!(launch(&url).game_id(), Some(id));
    }

    #[test]
    fn command_line() {
        let r = find_in_args(["irori", "--launch", "gog/123"]).unwrap();
        assert_eq!(
            r.action,
            ProtocolAction::Launch(LaunchUrl {
                runner: Some(Runner::Gog),
                app_name: "123".into(),
                args: vec![],
                alt_exe: None,
                no_gui: false,
            })
        );
        let r = find_in_args(["irori", "--launch=Fortnite"]).unwrap();
        assert!(matches!(r.action, ProtocolAction::Launch(ref l) if l.runner.is_none()));
        let r = find_in_args(["irori", "--no-gui", "heroic://launch?appName=x&gui=no"]).unwrap();
        assert_eq!(r.scheme, Scheme::Heroic);
        assert!(r.hides_window(false));
        assert!(find_in_args(["irori", "--foo"]).is_none());
    }

    #[test]
    fn addon_deep_link_accepts_valid_ids_and_returns_preview_consent_only() {
        let req = parse("irori://addon/community.midnight-shelf").unwrap();
        assert_eq!(req.scheme, Scheme::Irori);
        assert!(!req.hides_window(true));
        assert_eq!(
            req.action,
            ProtocolAction::AddonPreview(AddonPreviewRequest {
                addon_id: "community.midnight-shelf".into(),
                intent: AddonLinkIntent::PreviewAndConsent,
            })
        );

        let reverse_dns = parse("irori://addon/org.irori.ember_dusk").unwrap();
        assert_eq!(
            reverse_dns.action,
            ProtocolAction::AddonPreview(AddonPreviewRequest {
                addon_id: "org.irori.ember_dusk".into(),
                intent: AddonLinkIntent::PreviewAndConsent,
            })
        );

        // Even with install/silent query parameters, intent MUST remain PreviewAndConsent.
        let with_query = parse("irori://addon/community.ember?install=true&silent=1").unwrap();
        assert_eq!(
            with_query.action,
            ProtocolAction::AddonPreview(AddonPreviewRequest {
                addon_id: "community.ember".into(),
                intent: AddonLinkIntent::PreviewAndConsent,
            })
        );

        let built = addon_preview_url("community.midnight-shelf").unwrap();
        assert_eq!(built, "irori://addon/community.midnight-shelf");
        assert!(addon_preview_url("../escape").is_err());
    }

    #[test]
    fn addon_deep_link_rejects_traversal_uppercase_and_malformed_ids() {
        for bad in [
            "irori://addon/",
            "irori://addon",
            "irori://addon/..%2Fescape",
            "irori://addon/../community.ok",
            "irori://addon/foo/../community.ok",
            "irori://addon/community..bad",
            "irori://addon/.hidden",
            "irori://addon/trailing.",
            "irori://addon/Community.Upper",
            "irori://addon/community.bad/extra",
            "irori://addon/community.bad!char",
            "irori://addon/community%20space",
            "irori://addon/community%5Cslash",
            "heroic://addon/community.midnight-shelf",
        ] {
            assert!(parse(bad).is_err(), "expected `{bad}` to be rejected");
        }
    }
}
