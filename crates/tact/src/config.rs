// SPDX-License-Identifier: GPL-3.0-or-later
//! Build configs and CDN configs (`key = value` plain-text manifests).

use crate::key::Key;
use crate::{Error, Result};

/// A parsed `key = value ...` config file in file order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    entries: Vec<(String, Vec<String>)>,
}

impl Config {
    /// Parses a UTF-8 config document.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        const WHAT: &str = "config";
        let text = std::str::from_utf8(bytes).map_err(|_| Error::format(WHAT, "not UTF-8"))?;
        let mut entries: Vec<(String, Vec<String>)> = Vec::new();
        for (index, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (name, value) = line
                .split_once('=')
                .ok_or_else(|| Error::format(WHAT, format!("line {} has no `=`", index + 1)))?;
            let name = name.trim();
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            {
                return Err(Error::format(
                    WHAT,
                    format!("line {} has an invalid key {name:?}", index + 1),
                ));
            }
            if entries.iter().any(|(existing, _)| existing == name) {
                return Err(Error::format(WHAT, format!("duplicate key `{name}`")));
            }
            let values = value.split_whitespace().map(str::to_owned).collect();
            entries.push((name.to_owned(), values));
        }
        Ok(Self { entries })
    }

    /// Returns the whitespace-split values of `key`.
    pub fn get(&self, key: &str) -> Option<&[String]> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, values)| values.as_slice())
    }

    /// Returns the values of `key` joined by single spaces.
    pub fn get_text(&self, key: &str) -> Option<String> {
        self.get(key).map(|values| values.join(" "))
    }

    /// Iterates over all keys in file order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(name, _)| name.as_str())
    }

    /// Parses every value of `key` as a 16-byte [`Key`]; absent keys return an empty list.
    pub fn hashes(&self, key: &str) -> Result<Vec<Key>> {
        self.get(key)
            .unwrap_or_default()
            .iter()
            .map(|value| Key::parse(value, "config hash"))
            .collect()
    }

    fn required(&self, key: &str) -> Result<&[String]> {
        self.get(key)
            .filter(|values| !values.is_empty())
            .ok_or_else(|| Error::MissingConfigKey(key.to_owned()))
    }

    /// Parses a `content-key [encoding-key]` entry such as `install` or `encoding`.
    pub fn key_pair(&self, key: &str) -> Result<KeyPair> {
        let values = self.required(key)?;
        let keys = self.hashes(key)?;
        let first = keys
            .first()
            .copied()
            .ok_or_else(|| Error::MissingConfigKey(key.to_owned()))?;
        if values.len() > 2 {
            return Err(Error::format(
                "config",
                format!("`{key}` has {} values, expected 1 or 2", values.len()),
            ));
        }
        Ok(KeyPair {
            content: first,
            encoding: keys.get(1).copied(),
        })
    }

    /// Parses a `content-size [encoded-size]` entry such as `install-size`.
    pub fn size_pair(&self, key: &str) -> Result<SizePair> {
        let values = self.required(key)?;
        if values.len() > 2 {
            return Err(Error::format(
                "config",
                format!("`{key}` has {} values, expected 1 or 2", values.len()),
            ));
        }
        let number = |value: &String| {
            value.parse::<u64>().map_err(|_| {
                Error::format("config", format!("`{key}` value `{value}` is not a size"))
            })
        };
        let first = values
            .first()
            .ok_or_else(|| Error::MissingConfigKey(key.to_owned()))?;
        Ok(SizePair {
            content: number(first)?,
            encoded: values.get(1).map(number).transpose()?,
        })
    }
}

/// Content key and optional encoding key from a build config entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPair {
    pub content: Key,
    pub encoding: Option<Key>,
}

/// Decoded size and optional encoded (BLTE) size from a build config entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizePair {
    pub content: u64,
    pub encoded: Option<u64>,
}

/// Content and encoding keys for the build's encoding table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodingKeys {
    pub content: Key,
    pub encoding: Key,
}

/// Parsed TACT build configuration describing one product build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildConfig {
    config: Config,
}

impl BuildConfig {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            config: Config::parse(bytes)?,
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn get(&self, key: &str) -> Option<&[String]> {
        self.config.get(key)
    }

    pub fn root(&self) -> Result<Key> {
        Ok(self.config.key_pair("root")?.content)
    }

    pub fn install(&self) -> Result<KeyPair> {
        self.config.key_pair("install")
    }

    pub fn install_size(&self) -> Result<SizePair> {
        self.config.size_pair("install-size")
    }

    pub fn download(&self) -> Result<KeyPair> {
        self.config.key_pair("download")
    }

    pub fn download_size(&self) -> Result<SizePair> {
        self.config.size_pair("download-size")
    }

    pub fn encoding(&self) -> Result<EncodingKeys> {
        let pair = self.config.key_pair("encoding")?;
        let encoding = pair.encoding.ok_or_else(|| {
            Error::unsupported("build config", "`encoding` names no encoding key")
        })?;
        Ok(EncodingKeys {
            content: pair.content,
            encoding,
        })
    }

    pub fn encoding_size(&self) -> Result<SizePair> {
        self.config.size_pair("encoding-size")
    }

    pub fn build_name(&self) -> Option<String> {
        self.config.get_text("build-name")
    }

    pub fn build_uid(&self) -> Option<String> {
        self.config.get_text("build-uid")
    }

    pub fn build_product(&self) -> Option<String> {
        self.config.get_text("build-product")
    }
}

/// Parsed TACT CDN configuration naming archives and indexes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CdnConfig {
    config: Config,
}

impl CdnConfig {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            config: Config::parse(bytes)?,
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn get(&self, key: &str) -> Option<&[String]> {
        self.config.get(key)
    }

    pub fn archives(&self) -> Result<Vec<Key>> {
        self.config.hashes("archives")
    }

    pub fn archive_group(&self) -> Result<Option<Key>> {
        self.single("archive-group")
    }

    pub fn file_index(&self) -> Result<Option<Key>> {
        self.single("file-index")
    }

    pub fn patch_archives(&self) -> Result<Vec<Key>> {
        self.config.hashes("patch-archives")
    }

    fn single(&self, key: &str) -> Result<Option<Key>> {
        match self.config.hashes(key)?.as_slice() {
            [] => Ok(None),
            [single] => Ok(Some(*single)),
            many => Err(Error::format(
                "CDN config",
                format!("`{key}` has {} values, expected 1", many.len()),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILD: &str = "\
# Build Configuration

root = 0b2114d628183a245639ccd583aed7a0
install = 193E047056AF98FECFE79787D8211264 10d0a489d121fd1d687ccb550b4ea7c5
install-size = 35649 35044
download = e441f5b022b66102ff9b32a5a5ac7c2b d3a91badbf631be9c14d04e6e3460c32
download-size = 3369424 3057714
encoding = 93fe7f6bce3cead658ebdcc7e51fdf58 13d1c6ac36a6e0730300f81b6f9204f7
encoding-size = 8891878 8892044
build-name = 3.0.1.24371-retail
build-uid = w3
build-product = War3
build-comments = RC 3 - RETAIL HOTFIX
";

    const CDN: &str = "\
# CDN Configuration

archives = 01df68d4880781fb0eded797e7ddf57d 0335958aca9f4a22a2dc5a2e99117a57
archives-index-size = 127748 144228
archive-group = e75bddc0ad26138643dc347f539d2b99
patch-archives = 0727e238b7e18de2a2c584c84cb1ce52
file-index = 3e29bb6a00ee02e8b233899642afd008
";

    #[test]
    fn reads_build_and_cdn_configs() {
        let build = BuildConfig::parse(BUILD.as_bytes()).unwrap();
        assert_eq!(
            build.root().unwrap().to_string(),
            "0b2114d628183a245639ccd583aed7a0"
        );
        let install = build.install().unwrap();
        assert_eq!(
            install.content.to_string(),
            "193e047056af98fecfe79787d8211264"
        );
        assert_eq!(
            install.encoding.unwrap().to_string(),
            "10d0a489d121fd1d687ccb550b4ea7c5"
        );
        assert_eq!(
            build.install_size().unwrap(),
            SizePair {
                content: 35649,
                encoded: Some(35044)
            }
        );
        assert_eq!(
            build.encoding().unwrap().encoding.to_string(),
            "13d1c6ac36a6e0730300f81b6f9204f7"
        );
        assert_eq!(build.build_name().as_deref(), Some("3.0.1.24371-retail"));
        assert_eq!(build.build_uid().as_deref(), Some("w3"));
        assert_eq!(build.build_product().as_deref(), Some("War3"));

        let cdn = CdnConfig::parse(CDN.as_bytes()).unwrap();
        assert_eq!(cdn.archives().unwrap().len(), 2);
        assert!(cdn.archive_group().unwrap().is_some());
        assert!(cdn.file_index().unwrap().is_some());
        assert_eq!(cdn.patch_archives().unwrap().len(), 1);
    }

    #[test]
    fn rejects_malformed_configs_and_hashes() {
        assert!(Config::parse(b"no equals\n").is_err());
        assert!(Config::parse(b"= value\n").is_err());
        assert!(Config::parse(b"a b = c\n").is_err());
        assert!(Config::parse(b"a = 1\na = 2\n").is_err());
        assert!(Config::parse(&[0xff, b'=', b'1']).is_err());
        let bad = BuildConfig::parse(b"root = ../../../etc/passwd\ninstall-size = 12x\n").unwrap();
        assert!(matches!(bad.root(), Err(Error::Format { .. })));
        assert!(bad.install_size().is_err());
    }
}
