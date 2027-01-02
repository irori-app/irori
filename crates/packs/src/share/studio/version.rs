//! The public pack release is independent of the private draft format and
//! the per-screen readers. A copy starts its own release history.
use super::Design;
use serde_json::Value;
use std::{collections::BTreeMap, fmt};

const KEY: &str = "pack_version";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseStep {
    Patch,
    Minor,
    Major,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackVersion(u32, u32, u32);

impl Default for PackVersion {
    fn default() -> Self {
        Self(0, 1, 0)
    }
}

impl fmt::Display for PackVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl PackVersion {
    pub(in crate::share) fn read(raw: &str) -> Option<Self> {
        if raw.len() > 32 {
            return None;
        }
        let v = semver::Version::parse(raw).ok()?;
        if !v.build.is_empty() || !v.pre.is_empty() {
            return None;
        }
        Some(Self(
            v.major.try_into().ok()?,
            v.minor.try_into().ok()?,
            v.patch.try_into().ok()?,
        ))
    }

    pub(in crate::share) fn filename_suffix(self) -> String {
        if self == Self::default() {
            String::new()
        } else {
            format!("-{self}")
        }
    }

    pub fn next(self, step: ReleaseStep) -> Option<Self> {
        let Self(major, minor, patch) = self;
        Some(match step {
            ReleaseStep::Patch => Self(major, minor, patch.checked_add(1)?),
            ReleaseStep::Minor => Self(major, minor.checked_add(1)?, 0),
            ReleaseStep::Major => Self(major.checked_add(1)?, 0, 0),
        })
    }
}

impl Design {
    // Keep unknown versions opaque like other future draft fields. Only an
    // explicit exclusion in the editor may discard them.
    pub(super) fn restore_version(&mut self, fields: &mut BTreeMap<String, Value>) {
        if let Some(version) = fields
            .get(KEY)
            .and_then(Value::as_str)
            .and_then(PackVersion::read)
        {
            self.version = version;
            fields.remove(KEY);
        }
    }

    pub(super) fn stored_fields(&self) -> BTreeMap<String, Value> {
        let mut fields = self.private.fields.clone();
        if self.version != PackVersion::default() {
            fields.insert(KEY.into(), Value::String(self.version.to_string()));
        }
        fields
    }

    pub fn pack_version(&self) -> Option<PackVersion> {
        (!self.private.fields.contains_key(KEY)).then_some(self.version)
    }

    pub fn draft_filename(&self) -> String {
        format!("theme{}.irori-draft", self.version.filename_suffix())
    }

    pub fn advance(&mut self, step: ReleaseStep) {
        if let Some(next) = self.pack_version().and_then(|v| v.next(step)) {
            self.version = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_steps_reset_only_lower_numbers_and_never_wrap() {
        let version = PackVersion(1, 2, 3);
        assert_eq!(version.next(ReleaseStep::Patch), Some(PackVersion(1, 2, 4)));
        assert_eq!(version.next(ReleaseStep::Minor), Some(PackVersion(1, 3, 0)));
        assert_eq!(version.next(ReleaseStep::Major), Some(PackVersion(2, 0, 0)));
        let max = PackVersion(u32::MAX, u32::MAX, u32::MAX);
        assert_eq!(PackVersion::read(&max.to_string()), Some(max));
        for step in [ReleaseStep::Major, ReleaseStep::Minor, ReleaseStep::Patch] {
            assert_eq!(max.next(step), None);
        }
    }
}
