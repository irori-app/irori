//! Metadata only. Reading a menu must never start a worker or read the library.
use super::{ExtHostManager, ExtensionManifest};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandTarget {
    Palette,
    GameMenu,
}

impl CommandTarget {
    fn slot(self) -> &'static str {
        match self {
            Self::Palette => "sidebar_page",
            Self::GameMenu => "game_page_section",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandSpec {
    pub target: CommandTarget,
    pub action_id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
}

fn valid_label(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 80 && !s.chars().any(char::is_control)
}

impl ExtensionManifest {
    pub(crate) fn validate_commands(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        ensure!(
            self.commands.len() <= 6,
            "at most six commands per extension"
        );
        for cmd in &self.commands {
            ensure!(
                self.events.declared().any(|e| e == "ui.action")
                    && self.events.accepts("ui.slot")
                    && self
                        .permissions
                        .ui_slots
                        .iter()
                        .any(|s| s == cmd.target.slot()),
                "a command requires ui.slot, ui.action and the corresponding UI slot"
            );
            crate::ui_slot::validate_action_id(&cmd.action_id)?;
            ensure!(ids.insert(&cmd.action_id), "duplicate command action_id");
            ensure!(
                valid_label(&cmd.label)
                    && cmd.labels.len() <= 24
                    && cmd.labels.iter().all(|(k, v)| !k.is_empty()
                        && k.len() <= 24
                        && k.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                        && valid_label(v)),
                "invalid command label or locale"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredCommand {
    pub ext_id: String,
    pub action_id: String,
    pub label: String,
    pub revision: u64,
}

impl ExtHostManager {
    pub fn commands(&self, target: CommandTarget, locale: &str) -> Vec<RegisteredCommand> {
        if self.host_failure().is_some() || self.is_suppressed() {
            return Vec::new();
        }
        let revision = self.extension_revision();
        let locale = locale.replace('-', "_");
        let base = locale.split('_').next().unwrap_or_default();
        let mut out = Vec::new();
        for manifest in self.subscribers(&format!("ui.action/{}", target.slot())) {
            if manifest.commands.is_empty() || manifest.validate_commands().is_err() {
                continue;
            }
            for cmd in manifest.commands.into_iter().filter(|c| c.target == target) {
                let label = cmd
                    .labels
                    .get(&locale)
                    .or_else(|| cmd.labels.get(&locale.replace('_', "-")))
                    .or_else(|| cmd.labels.get(base))
                    .unwrap_or(&cmd.label);
                out.push(RegisteredCommand {
                    label: format!("{} · {label}", manifest.id),
                    action_id: cmd.action_id,
                    ext_id: manifest.id.clone(),
                    revision,
                });
                if out.len() == 36 {
                    return out;
                }
            }
        }
        out
    }
}
