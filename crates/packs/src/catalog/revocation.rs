//! Post-install revocation matching (`advisory` vs `critical`), semver range
//! checks, periodic opt-in eligibility, and `Notice`-compatible payloads.

use irori_core::{Notice, NoticeLevel};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use super::types::{AddonKind, CatalogError, MAX_CATALOG_ENVELOPE_BYTES};

/// Version selector inside a [`RevocationEntry`]: `"*"` or an explicit list of
/// semver version strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevokedVersions {
    /// Matches every version (`"*"`).
    All,
    /// Matches any listed semver version.
    List(Vec<String>),
}

impl Serialize for RevokedVersions {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::All => serializer.serialize_str("*"),
            Self::List(list) => list.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for RevokedVersions {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = RevokedVersions;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(r#""*" or a non-empty list of semver version strings"#)
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                if v == "*" {
                    Ok(RevokedVersions::All)
                } else {
                    Err(E::invalid_value(de::Unexpected::Str(v), &self))
                }
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(item) = seq.next_element::<String>()? {
                    let trimmed = item.trim();
                    if trimmed.is_empty() {
                        return Err(de::Error::invalid_value(
                            de::Unexpected::Str(&item),
                            &"non-empty semver version string",
                        ));
                    }
                    out.push(trimmed.to_string());
                }
                if out.is_empty() {
                    return Err(de::Error::invalid_length(0, &self));
                }
                Ok(RevokedVersions::List(out))
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

impl RevokedVersions {
    /// Return whether `installed_version` matches this revocation version spec.
    pub fn matches(&self, installed_version: &str) -> bool {
        let installed = installed_version.trim();
        if installed.is_empty() {
            return false;
        }
        match self {
            Self::All => true,
            Self::List(list) => list
                .iter()
                .any(|candidate| versions_match(installed, candidate)),
        }
    }
}

/// Revocation severity level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RevocationSeverity {
    /// Warn the user without automatically disabling the addon.
    Advisory,
    /// Disable the affected pack or extension while preserving games and `UserData`.
    Critical,
}

/// Revocation entry embedded inside a signed `catalog.json` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevocationEntry {
    pub id: String,
    pub versions: RevokedVersions,
    pub severity: RevocationSeverity,
    pub reason: String,
}

impl RevocationEntry {
    /// Return whether this entry applies to `(id, version)`.
    pub fn matches(&self, id: &str, version: &str) -> bool {
        self.id == id && self.versions.matches(version)
    }
}

/// Reference to a locally installed pack or extension checked against revocations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledAddonRef {
    pub id: String,
    pub version: String,
    pub kind: AddonKind,
}

/// Action to apply when a revocation matches an installed addon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RevocationAction {
    /// Keep addon enabled and display an advisory warning notice.
    AdviseOnly,
    /// Disable the affected pack or extension while strictly preserving games
    /// and `UserData`.
    DisableAddon {
        id: String,
        kind: AddonKind,
        /// Always `true`: revocations never delete user games or `UserData`.
        preserve_games_and_userdata: bool,
    },
}

/// Serializable notification payload convertible directly to [`irori_core::Notice`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevocationNoticePayload {
    pub addon_id: String,
    pub version: String,
    pub kind: AddonKind,
    pub severity: RevocationSeverity,
    pub disabled: bool,
    pub preserve_games_and_userdata: bool,
    pub title: String,
    pub message: String,
}

impl RevocationNoticePayload {
    /// Convert into an [`irori_core::Notice`] ready for `EventBus::notice`.
    pub fn to_notice(&self) -> Notice {
        let level = match self.severity {
            RevocationSeverity::Critical => NoticeLevel::Error,
            RevocationSeverity::Advisory => NoticeLevel::Warning,
        };
        Notice::new(level, self.title.clone()).message(self.message.clone())
    }
}

/// A matched revocation with its concrete remediation action and notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevocationMatch {
    pub addon: InstalledAddonRef,
    pub entry: RevocationEntry,
    pub action: RevocationAction,
    pub notice_payload: RevocationNoticePayload,
}

impl RevocationMatch {
    /// Convert this match's notification payload into an [`irori_core::Notice`].
    pub fn to_notice(&self) -> Notice {
        self.notice_payload.to_notice()
    }
}

/// Combined outcome of evaluating installed addons against catalog revocations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RevocationEvaluation {
    pub matches: Vec<RevocationMatch>,
}

impl RevocationEvaluation {
    /// Return every `DisableAddon` action produced by `critical` revocations.
    pub fn critical_disable_actions(&self) -> Vec<&RevocationAction> {
        self.matches
            .iter()
            .filter(|m| matches!(m.action, RevocationAction::DisableAddon { .. }))
            .map(|m| &m.action)
            .collect()
    }

    /// Return `Notice` payloads for all matches (critical and advisory).
    pub fn notices(&self) -> Vec<Notice> {
        self.matches
            .iter()
            .map(RevocationMatch::to_notice)
            .collect()
    }
}

/// Find the first `critical` revocation matching `(id, version)`, if any.
pub fn find_critical_revocation<'a>(
    id: &str,
    version: &str,
    revocations: &'a [RevocationEntry],
) -> Option<&'a RevocationEntry> {
    revocations
        .iter()
        .find(|entry| entry.severity == RevocationSeverity::Critical && entry.matches(id, version))
}

/// Parse a JSON array of [`RevocationEntry`] values with a strict byte cap.
pub fn parse_revocation_entries_bytes(bytes: &[u8]) -> Result<Vec<RevocationEntry>, CatalogError> {
    if bytes.len() > MAX_CATALOG_ENVELOPE_BYTES {
        return Err(CatalogError::PayloadTooLarge {
            kind: "revocations",
            len: bytes.len(),
            max: MAX_CATALOG_ENVELOPE_BYTES,
        });
    }
    serde_json::from_slice(bytes).map_err(|e| CatalogError::MalformedJson {
        kind: "revocations",
        detail: e.to_string(),
    })
}

/// Evaluate `installed` packs and extensions against `revocations`.
///
/// If multiple revocation entries match the same installed addon, `critical`
/// takes precedence over `advisory` so an advisory entry cannot mask a disable
/// action.
pub fn evaluate_revocations(
    installed: &[InstalledAddonRef],
    revocations: &[RevocationEntry],
) -> RevocationEvaluation {
    let mut matches = Vec::new();
    for addon in installed {
        let matched = revocations
            .iter()
            .filter(|entry| entry.matches(&addon.id, &addon.version))
            .max_by_key(|entry| match entry.severity {
                RevocationSeverity::Advisory => 0u8,
                RevocationSeverity::Critical => 1u8,
            });
        let Some(entry) = matched else {
            continue;
        };
        let (action, disabled, title, message) = match entry.severity {
            RevocationSeverity::Critical => (
                RevocationAction::DisableAddon {
                    id: addon.id.clone(),
                    kind: addon.kind,
                    preserve_games_and_userdata: true,
                },
                true,
                format!("Disabled revoked addon: {}", addon.id),
                format!(
                    "{} ({}) was disabled due to a critical security revocation: {}. Your games and library data were preserved.",
                    addon.id, addon.version, entry.reason
                ),
            ),
            RevocationSeverity::Advisory => (
                RevocationAction::AdviseOnly,
                false,
                format!("Security advisory for addon: {}", addon.id),
                format!(
                    "{} ({}) has an advisory notice: {}",
                    addon.id, addon.version, entry.reason
                ),
            ),
        };
        let notice_payload = RevocationNoticePayload {
            addon_id: addon.id.clone(),
            version: addon.version.clone(),
            kind: addon.kind,
            severity: entry.severity,
            disabled,
            preserve_games_and_userdata: true,
            title,
            message,
        };
        matches.push(RevocationMatch {
            addon: addon.clone(),
            entry: entry.clone(),
            action,
            notice_payload,
        });
    }
    RevocationEvaluation { matches }
}

/// Whether opt-in periodic revocation checks should run in the background:
/// requires explicit opt-in, online connectivity, and at least one installed
/// extension.
pub fn should_run_periodic_revocation_check(
    opt_in_enabled: bool,
    installed: &[InstalledAddonRef],
    working_offline: bool,
) -> bool {
    opt_in_enabled && !working_offline && installed.iter().any(|a| a.kind == AddonKind::Extension)
}

/// Parsed SemVer 2.0.0 core + pre-release tuple (ignoring `+build` metadata).
#[derive(Debug, PartialEq, Eq)]
struct ParsedSemver<'a> {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<&'a str>,
}

fn parse_semver(raw: &str) -> Option<ParsedSemver<'_>> {
    let trimmed = raw.trim();
    let without_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    // Per SemVer 2.0.0 §10, build metadata (+...) does not affect version equality.
    let without_build = without_v
        .split_once('+')
        .map_or(without_v, |(before, _)| before);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, Some(p)),
        Some(_) => return None,
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(ParsedSemver {
        major,
        minor,
        patch,
        pre,
    })
}

fn versions_match(installed: &str, candidate: &str) -> bool {
    match (parse_semver(installed), parse_semver(candidate)) {
        (Some(a), Some(b)) => a == b,
        _ => installed.trim() == candidate.trim(),
    }
}
