//! Account-scoped snapshot shared by Steam readers and checked writers.

use std::path::PathBuf;

/// Stored separately from Steam. Never infer ownership from an option's name.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LaunchRecord {
    pub version: u8,
    pub original: Option<String>,
    pub applied: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchOptionsState {
    pub line: Option<String>,
    pub steam_running: bool,
    pub can_close_steam: bool,
    pub account_file: PathBuf,
    pub record: Option<LaunchRecord>,
}

impl LaunchOptionsState {
    pub fn matches_source(&self, other: &Self) -> bool {
        self.account_file == other.account_file
            && self.line == other.line
            && self.record == other.record
    }

    pub fn original(&self) -> Option<&str> {
        match &self.record {
            Some(r) if r.applied == self.line => r.original.as_deref(),
            _ => self.line.as_deref(),
        }
    }
}

/// None leaves the launch line untouched. Some(None) clears it explicitly.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SteamEdit {
    pub expected: LaunchOptionsState,
    pub launch: Option<Option<String>>,
    pub managed: bool,
    pub compat: Option<Option<String>>,
}
