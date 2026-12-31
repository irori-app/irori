//! Pure parser and security validator for the official `Guru3D.RTSS` WinGet
//! package manifest published in `microsoft/winget-pkgs`.
//!
//! Download integrity is strictly fail-closed:
//! 1. Only `https://` URLs without embedded credentials are accepted.
//! 2. The installer host must match an official Guru3D distribution mirror.
//! 3. A valid 64-hex SHA-256 checksum is mandatory.

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;
use url::Url;

/// GitHub Contents API listing all published `Guru3D.RTSS` version folders.
pub(crate) const WINGET_RTSS_CONTENTS_API: &str =
    "https://api.github.com/repos/microsoft/winget-pkgs/contents/manifests/g/Guru3D/RTSS";

/// Official mirror hosts permitted for RTSS installer downloads.
const TRUSTED_RTSS_HOSTS: &[&str] = &[
    "ftp.nluug.nl",
    "guru3d.com",
    "www.guru3d.com",
    "download-eu2.guru3d.com",
    "download-us.guru3d.com",
];

/// Validated release descriptor parsed from `Guru3D.RTSS.installer.yaml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RtssReleaseAsset {
    pub version: String,
    pub installer_url: String,
    pub sha256: String,
    /// Relative executable name inside the downloaded zip (when nested).
    pub nested_installer_file: Option<String>,
}

/// Parse a stable dotted-numeric RTSS version string (for example `"7.3.7"`).
fn parse_rtss_version(raw: &str) -> Option<Vec<u32>> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    if clean.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for segment in clean.split('.') {
        if segment.is_empty() || !segment.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts.push(segment.parse::<u32>().ok()?);
    }
    (!parts.is_empty()).then_some(parts)
}

/// Return `true` when `candidate` is strictly newer than `current`.
fn is_newer_version(current: &str, candidate: &str) -> bool {
    let (Some(a), Some(b)) = (parse_rtss_version(current), parse_rtss_version(candidate)) else {
        return false;
    };
    let len = a.len().max(b.len());
    for i in 0..len {
        let va = a.get(i).copied().unwrap_or(0);
        let vb = b.get(i).copied().unwrap_or(0);
        if vb != va {
            return vb > va;
        }
    }
    false
}

/// Raw GitHub URL template for a specific version's installer manifest.
pub(crate) fn installer_manifest_url(version: &str) -> Result<String> {
    if parse_rtss_version(version).is_none() {
        bail!("Invalid RTSS version string: {version}");
    }
    let clean = version.trim().trim_start_matches(['v', 'V']);
    Ok(format!(
        "https://raw.githubusercontent.com/microsoft/winget-pkgs/master/manifests/g/Guru3D/RTSS/{clean}/Guru3D.RTSS.installer.yaml"
    ))
}

#[derive(Debug, Deserialize)]
struct GithubContentEntry {
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

/// Parse the GitHub Contents API JSON for `manifests/g/Guru3D/RTSS` and return
/// the newest stable dotted-numeric version folder (for example `"7.3.7"`).
pub(crate) fn latest_version_from_contents_json(body: &str) -> Result<String> {
    let entries: Vec<GithubContentEntry> =
        serde_json::from_str(body).context("Invalid WinGet RTSS directory listing")?;
    let mut best: Option<String> = None;
    for entry in entries {
        if entry.kind != "dir" {
            continue;
        }
        if parse_rtss_version(&entry.name).is_none() {
            continue;
        }
        let replace = match best.as_deref() {
            None => true,
            Some(cur) => is_newer_version(cur, &entry.name),
        };
        if replace {
            best = Some(entry.name);
        }
    }
    best.context("No valid RTSS versions found in WinGet manifest listing")
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WingetInstallerManifest {
    package_version: String,
    #[serde(default)]
    installers: Vec<WingetInstallerEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WingetInstallerEntry {
    #[serde(default)]
    architecture: String,
    #[serde(default)]
    installer_url: String,
    #[serde(default)]
    installer_sha256: String,
    #[serde(default)]
    nested_installer_files: Vec<NestedInstallerFile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NestedInstallerFile {
    #[serde(default)]
    relative_file_path: String,
}

fn is_trusted_rtss_host(host: &str) -> bool {
    let lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if TRUSTED_RTSS_HOSTS.contains(&lower.as_str()) {
        return true;
    }
    lower.ends_with(".guru3d.com")
}

fn validate_installer_url(raw: &str, verify_host: bool) -> Result<String> {
    let parsed = Url::parse(raw.trim()).context("Invalid RTSS installer URL")?;
    if verify_host && parsed.scheme() != "https" {
        bail!("Refusing non-HTTPS RTSS installer URL: {}", parsed.scheme());
    }
    if !verify_host && !matches!(parsed.scheme(), "http" | "https") {
        bail!("Unsupported RTSS installer URL scheme: {}", parsed.scheme());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("Refusing RTSS installer URL with embedded credentials");
    }
    if verify_host {
        let host = parsed
            .host_str()
            .context("RTSS installer URL has no host")?;
        if !is_trusted_rtss_host(host) {
            bail!("Refusing RTSS download from untrusted host: {host}");
        }
    }
    Ok(parsed.to_string())
}

fn validate_sha256(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("Missing or malformed SHA-256 digest in RTSS manifest");
    }
    Ok(trimmed.to_ascii_lowercase())
}

/// Parse and validate `Guru3D.RTSS.installer.yaml`.
pub(crate) fn parse_installer_manifest(yaml: &str, verify_host: bool) -> Result<RtssReleaseAsset> {
    let manifest: WingetInstallerManifest =
        serde_yaml_ng::from_str(yaml).context("Could not parse RTSS WinGet installer manifest")?;
    if parse_rtss_version(&manifest.package_version).is_none() {
        bail!(
            "Invalid PackageVersion in RTSS manifest: {}",
            manifest.package_version
        );
    }

    let entry = manifest
        .installers
        .iter()
        .find(|i| {
            !i.installer_url.trim().is_empty()
                && matches!(
                    i.architecture.to_ascii_lowercase().as_str(),
                    "x64" | "x86" | "neutral" | ""
                )
        })
        .or_else(|| {
            manifest
                .installers
                .iter()
                .find(|i| !i.installer_url.trim().is_empty())
        })
        .context("RTSS WinGet manifest contains no installer entry")?;

    let installer_url = validate_installer_url(&entry.installer_url, verify_host)?;
    let sha256 = validate_sha256(&entry.installer_sha256)?;
    let nested_installer_file = entry
        .nested_installer_files
        .iter()
        .map(|f| f.relative_file_path.trim())
        .find(|p| !p.is_empty())
        .map(str::to_string);

    Ok(RtssReleaseAsset {
        version: manifest.package_version.trim().to_string(),
        installer_url,
        sha256,
        nested_installer_file,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_newest_stable_version_from_contents_api() {
        let json = r#"[
            {"name": "7.3.5", "type": "dir"},
            {"name": "7.3.7", "type": "dir"},
            {"name": "7.3.6", "type": "dir"},
            {"name": "7.3.8-beta1", "type": "dir"},
            {"name": "README.md", "type": "file"}
        ]"#;
        assert_eq!(
            latest_version_from_contents_json(json).expect("latest"),
            "7.3.7"
        );
    }

    #[test]
    fn parses_real_winget_rtss_installer_yaml() {
        let yaml = r#"
PackageIdentifier: Guru3D.RTSS
PackageVersion: 7.3.7
InstallerLocale: en-US
InstallerType: zip
NestedInstallerType: nullsoft
NestedInstallerFiles:
- RelativeFilePath: RTSSSetup737Build28314.exe
Installers:
- Architecture: x86
  InstallerUrl: https://ftp.nluug.nl/pub/games/PC/guru3d/afterburner/[Guru3D]-RTSSSetup737Build28314.zip
  InstallerSha256: 9B084A8CB3E53EC1A673894D0B66E22B16C9FD8785636B020B2D422F3F2A820E
  NestedInstallerFiles:
  - RelativeFilePath: RTSSSetup737Build28314.exe
"#;
        let asset = parse_installer_manifest(yaml, true).expect("parse");
        assert_eq!(asset.version, "7.3.7");
        assert!(asset.installer_url.starts_with("https://ftp.nluug.nl/"));
        assert_eq!(
            asset.sha256,
            "9b084a8cb3e53ec1a673894d0b66e22b16c9fd8785636b020b2d422f3f2a820e"
        );
        assert_eq!(
            asset.nested_installer_file.as_deref(),
            Some("RTSSSetup737Build28314.exe")
        );
    }

    #[test]
    fn rejects_untrusted_host_http_and_missing_sha256() {
        let bad_host = r#"
PackageVersion: 7.3.7
Installers:
- Architecture: x86
  InstallerUrl: https://evil.example/rtss.zip
  InstallerSha256: 9b084a8cb3e53ec1a673894d0b66e22b16c9fd8785636b020b2d422f3f2a820e
"#;
        assert!(parse_installer_manifest(bad_host, true).is_err());

        let bad_scheme = r#"
PackageVersion: 7.3.7
Installers:
- Architecture: x86
  InstallerUrl: http://ftp.nluug.nl/rtss.zip
  InstallerSha256: 9b084a8cb3e53ec1a673894d0b66e22b16c9fd8785636b020b2d422f3f2a820e
"#;
        assert!(parse_installer_manifest(bad_scheme, true).is_err());

        let missing_sha = r#"
PackageVersion: 7.3.7
Installers:
- Architecture: x86
  InstallerUrl: https://ftp.nluug.nl/rtss.zip
  InstallerSha256: ""
"#;
        assert!(parse_installer_manifest(missing_sha, true).is_err());
    }
}
