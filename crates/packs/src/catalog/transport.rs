//! Test-only transport selected at build time. A rehearsal never falls back
//! to the public network. Both transports share the same verification gates.
use std::path::Path;

use anyhow::{Context as _, Result, ensure};

/// A runtime environment variable alone cannot enable the rehearsal transport.
pub const fn rehearsal_enabled() -> bool {
    matches!(option_env!("IRORI_ADDONS_REHEARSAL"), Some(flag) if matches!(flag.as_bytes(), [b'1']))
        && matches!(option_env!("IRORI_ADDONS_ROOT_JSON"), Some(root) if !root.trim_ascii().is_empty())
}

/// Read a bounded response for a rehearsal build. Call on a worker. Treat its
/// contents as untrusted, just like a response from the public transport.
pub fn rehearsal_bytes(url: &str, limit: usize) -> Result<Vec<u8>> {
    ensure!(rehearsal_enabled(), "rehearsal transport unavailable");
    let dir = std::env::var_os("IRORI_REHEARSAL_DIR").context("missing rehearsal directory")?;
    let path = Path::new(&dir);
    ensure!(
        path.is_absolute(),
        "expected an absolute rehearsal directory"
    );
    read_response(path, url, limit)
}

pub(super) fn read_response(root: &Path, url: &str, limit: usize) -> Result<Vec<u8>> {
    let relative = url
        .strip_prefix("https://addons.irori.app/")
        .context("unrecognized rehearsal origin")?;
    let ceiling = match relative {
        "v1/catalog.json" => super::MAX_CATALOG_ENVELOPE_BYTES,
        "v1/root.json" => super::MAX_ROOT_ENVELOPE_BYTES,
        "v1/metrics.json" => super::MAX_METRICS_BYTES,
        _ => {
            let name = relative
                .strip_prefix("v1/packages/")
                .context("invalid rehearsal path")?;
            ensure!(
                name.len() <= 255
                    && name.ends_with(".zip")
                    && !name.starts_with('.')
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_+.".contains(&b)),
                "invalid rehearsal package name"
            );
            limit
        }
    };
    crate::validate::read_pack_file(root, relative, limit.min(ceiling))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rehearsal_is_bounded_and_confined_to_the_reviewed_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("v1/packages");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("irori.backlog-1.0.1.irori-ext.zip"), b"abc").unwrap();
        std::fs::write(tmp.path().join("v1/catalog.json"), b"{}").unwrap();
        let valid = "https://addons.irori.app/v1/packages/irori.backlog-1.0.1.irori-ext.zip";
        let read = |url, n| read_response(tmp.path(), url, n);
        assert_eq!(read(valid, 3).unwrap(), b"abc");
        assert_eq!(
            read("https://addons.irori.app/v1/catalog.json", 2).unwrap(),
            b"{}"
        );
        assert!(read(valid, 2).is_err());
        for invalid in [
            "http://addons.irori.app/v1/catalog.json",
            "https://addons.irori.app.invalid/v1/catalog.json",
            "https://localhost/v1/catalog.json",
            "https://addons.irori.app/v1/packages/../catalog.json",
            "https://addons.irori.app/v1/packages/%2e%2e%2fextra.zip",
            "https://addons.irori.app/v1/packages/other/a.zip",
            "https://addons.irori.app/v1/packages/irori.backlog-1.0.1.irori-ext.zip?key=x",
            "https://addons.irori.app/v1/other",
        ] {
            assert!(read(invalid, 8).is_err());
        }
        if !rehearsal_enabled() {
            assert!(rehearsal_bytes(valid, 3).is_err());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join("v1/catalog.json"), dir.join("link.zip"))
                .unwrap();
            assert!(read("https://addons.irori.app/v1/packages/link.zip", 4).is_err());
        }
    }
}
