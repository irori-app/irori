// SPDX-License-Identifier: GPL-3.0-or-later
//! Tag bitmask evaluation for TACT install and download manifests.
//!
//! Supports platform (`Windows`, `OSX`), architecture (`x86_64`, `arm64`,
//! `x86_32`), and locale (`enUS`, `ptBR`, etc.) filtering using Blizzard's
//! colon-separated tag query grammar (`Windows x86_64 enUS speech?:...`).

use std::collections::BTreeMap;
use std::fmt;

/// Tag kind used for optional extras (such as high-resolution textures) that
/// are excluded unless explicitly requested.
pub const EXTRA: u16 = 0x4000;

/// Full-resolution texture tag name.
pub const FULL: &str = "hires";

/// Reduced-resolution fallback tag used when neither `FULL` nor `REDUCED` is named.
pub const REDUCED: &str = "lowres";

/// Base-game tag name used when optional DLC tags of the same kind are not requested.
pub const BASE: &str = "_reserved_";

/// Target operating system tag in Blizzard manifests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    Windows,
    Osx,
}

impl Platform {
    /// Returns the canonical manifest tag name (`"Windows"` or `"OSX"`).
    pub const fn tag_name(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Osx => "OSX",
        }
    }
}

/// Target CPU architecture tag in Blizzard manifests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Arch {
    X86_64,
    Arm64,
    X86_32,
}

impl Arch {
    /// Returns the canonical manifest tag name (`"x86_64"`, `"arm64"`, `"x86_32"`).
    pub const fn tag_name(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Arm64 => "arm64",
            Self::X86_32 => "x86_32",
        }
    }
}

/// One tag entry with its bitmask over manifest entries (MSB-first per byte).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    /// Product-specific tag kind; tags sharing a kind are alternatives.
    pub kind: u16,
    bits: Vec<u8>,
}

impl Tag {
    pub(crate) fn new(name: String, kind: u16, bits: Vec<u8>) -> Self {
        Self { name, kind, bits }
    }

    pub(crate) fn bits(&self) -> &[u8] {
        &self.bits
    }

    /// Returns whether entry `index` carries this tag.
    pub fn contains(&self, index: usize) -> bool {
        self.bits
            .get(index / 8)
            .is_some_and(|byte| byte & (0x80 >> (index % 8)) != 0)
    }
}

/// A parsed tag query such as `Windows x86_64 US? enUS speech?:Windows x86_64 US? enUS text?`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagQuery {
    groups: Vec<Vec<Word>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    name: String,
    optional: bool,
}

/// Bitmask of manifest entry indices selected by a [`TagQuery`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    bits: Vec<u8>,
    /// Required (non-`?`) tag names that the manifest did not define.
    pub unknown: Vec<String>,
}

impl Wanted {
    /// Returns whether entry `index` is selected.
    pub fn contains(&self, index: usize) -> bool {
        let byte = self.bits.get(index / 8).copied().unwrap_or_default();
        byte & (0x80 >> (index % 8)) != 0
    }
}

impl TagQuery {
    /// Parses a colon-separated tag query string.
    pub fn parse(text: &str) -> Self {
        let word = |token: &str| Word {
            name: token.trim_end_matches('?').to_owned(),
            optional: token.ends_with('?'),
        };
        let groups = text
            .split(':')
            .map(|group| group.split_whitespace().map(word).collect::<Vec<_>>())
            .filter(|group| !group.is_empty())
            .collect();
        Self { groups }
    }

    /// Builds a standard two-group (`speech?` and `text?`) tag query for
    /// `platform`, `arch`, optional region (e.g. `"US"`), and `locale` (e.g. `"enUS"` or `"ptBR"`).
    pub fn for_platform(
        platform: Platform,
        arch: Arch,
        region: Option<&str>,
        locale: &str,
    ) -> Self {
        Self::for_install(platform, arch, region, locale, locale)
    }

    /// Builds a standard two-group tag query with distinct text and speech locales.
    pub fn for_install(
        platform: Platform,
        arch: Arch,
        region: Option<&str>,
        text_locale: &str,
        speech_locale: &str,
    ) -> Self {
        let build_group = |locale: &str, channel: &str| -> Vec<Word> {
            let mut words = vec![
                Word {
                    name: platform.tag_name().to_owned(),
                    optional: false,
                },
                Word {
                    name: arch.tag_name().to_owned(),
                    optional: true,
                },
            ];
            if let Some(reg) = region.filter(|r| !r.is_empty()) {
                words.push(Word {
                    name: reg.to_ascii_uppercase(),
                    optional: true,
                });
            }
            if !locale.is_empty() {
                words.push(Word {
                    name: locale.to_owned(),
                    optional: true,
                });
            }
            words.push(Word {
                name: channel.to_owned(),
                optional: true,
            });
            words
        };
        Self {
            groups: vec![
                build_group(speech_locale, "speech"),
                build_group(text_locale, "text"),
            ],
        }
    }

    /// Evaluates this query against `tags` for a manifest of `entries` items.
    pub fn select(&self, tags: &[Tag], entries: usize) -> Wanted {
        let length = entries.div_ceil(8);
        let mut unknown = Vec::new();
        let mut bits = vec![if self.groups.is_empty() { 0xff } else { 0 }; length];

        for group in &self.groups {
            let mut kinds: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
            for word in group {
                let mut found = false;
                for tag in tags.iter().filter(|tag| tag.name == word.name) {
                    found = true;
                    let kind = kinds.entry(tag.kind).or_insert_with(|| vec![0; length]);
                    combine(kind, tag.bits(), |a, b| a | b);
                }
                if !found && !word.optional && !unknown.contains(&word.name) {
                    unknown.push(word.name.clone());
                }
            }

            // Exclude unrequested optional extras.
            let mut marked = vec![0u8; length];
            for tag in tags.iter().filter(|tag| tag.kind == EXTRA) {
                combine(&mut marked, tag.bits(), |a, b| a | b);
            }
            let extras = kinds.entry(EXTRA).or_insert_with(|| vec![0; length]);
            combine(extras, &marked, |a, b| a | !b);

            if let Some(full) = tags.iter().find(|tag| tag.name == FULL)
                && let Some(reduced) = tags.iter().find(|tag| tag.name == REDUCED)
                && full.kind == reduced.kind
            {
                kinds
                    .entry(full.kind)
                    .or_insert_with(|| reduced.bits().to_vec());
            }
            for base in tags.iter().filter(|tag| tag.name == BASE) {
                kinds
                    .entry(base.kind)
                    .or_insert_with(|| base.bits().to_vec());
            }

            let mut all = vec![0xffu8; length];
            for kind in kinds.values() {
                combine(&mut all, kind, |a, b| a & b);
            }
            combine(&mut bits, &all, |a, b| a | b);
        }

        Wanted { bits, unknown }
    }
}

fn combine(into: &mut [u8], with: &[u8], how: impl Fn(u8, u8) -> u8) {
    for (a, b) in into.iter_mut().zip(with) {
        *a = how(*a, *b);
    }
}

impl fmt::Display for TagQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (group_index, group) in self.groups.iter().enumerate() {
            if group_index > 0 {
                f.write_str(":")?;
            }
            for (word_index, word) in group.iter().enumerate() {
                if word_index > 0 {
                    f.write_str(" ")?;
                }
                f.write_str(&word.name)?;
                if word.optional {
                    f.write_str("?")?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::install_manifest;
    use crate::install::InstallManifest;
    use crate::key::Key;

    fn sample_manifest() -> InstallManifest {
        let entries: Vec<(&str, Key, u32)> = (0..9).map(|_| ("f", Key::default(), 1)).collect();
        let tags: &[(&str, u16, &[usize])] = &[
            ("Windows", 1, &[0, 1, 2, 3, 8]),
            ("OSX", 1, &[4, 5, 8]),
            ("x86_64", 4, &[0, 1, 2, 3, 4, 8]),
            ("arm64", 4, &[4, 5, 8]),
            ("enUS", 2, &[0, 1, 4, 8]),
            ("ptBR", 2, &[2, 3, 5, 8]),
            ("speech", 3, &[0, 2, 4, 5]),
            ("text", 3, &[1, 3, 8]),
            ("HighRes", EXTRA, &[6]),
            ("code", EXTRA, &[7]),
        ];
        InstallManifest::parse(&install_manifest(tags, &entries)).unwrap()
    }

    fn indices(manifest: &InstallManifest, query: &TagQuery) -> (Vec<usize>, Vec<String>) {
        let wanted = query.select(manifest.tags(), manifest.entries().len());
        let picked = (0..manifest.entries().len())
            .filter(|&i| wanted.contains(i))
            .collect();
        (picked, wanted.unknown)
    }

    #[test]
    fn filters_windows_vs_osx_arch_and_locale() {
        let manifest = sample_manifest();
        let win_en = TagQuery::for_platform(Platform::Windows, Arch::X86_64, Some("US"), "enUS");
        assert_eq!(indices(&manifest, &win_en).0, [0, 1, 8]);

        let osx_arm_pt = TagQuery::for_platform(Platform::Osx, Arch::Arm64, Some("US"), "ptBR");
        assert_eq!(indices(&manifest, &osx_arm_pt).0, [5, 8]);

        let mixed = TagQuery::for_install(Platform::Windows, Arch::X86_64, None, "ptBR", "enUS");
        assert_eq!(indices(&manifest, &mixed).0, [0, 3, 8]);
    }

    #[test]
    fn excludes_unrequested_extras_and_handles_dlc_base() {
        let manifest = sample_manifest();
        assert_eq!(
            indices(&manifest, &TagQuery::parse("US?")).0,
            [0, 1, 2, 3, 4, 5, 8]
        );
        assert_eq!(
            indices(&manifest, &TagQuery::parse("code")).0,
            [0, 1, 2, 3, 4, 5, 7, 8]
        );
        assert_eq!(
            indices(&manifest, &TagQuery::parse("")).0,
            [0, 1, 2, 3, 4, 5, 6, 7, 8]
        );

        let entries: Vec<(&str, Key, u32)> = (0..4).map(|_| ("f", Key::default(), 1)).collect();
        let dlc_tags: &[(&str, u16, &[usize])] = &[
            ("Windows", 1, &[0, 1, 2, 3]),
            (BASE, 3, &[0, 1]),
            ("ARX1", 3, &[0, 1, 2, 3]),
        ];
        let dlc_manifest = InstallManifest::parse(&install_manifest(dlc_tags, &entries)).unwrap();
        assert_eq!(
            indices(&dlc_manifest, &TagQuery::parse("Windows US?")).0,
            [0, 1]
        );
        assert_eq!(
            indices(&dlc_manifest, &TagQuery::parse("Windows ARX1? US?")).0,
            [0, 1, 2, 3]
        );
    }

    #[test]
    fn formats_query_round_trip() {
        let text = "Windows x86_64? US? enUS? speech?:Windows x86_64? US? enUS? text?";
        let query = TagQuery::for_platform(Platform::Windows, Arch::X86_64, Some("US"), "enUS");
        assert_eq!(query.to_string(), text);
        assert_eq!(TagQuery::parse(text), query);
    }
}
