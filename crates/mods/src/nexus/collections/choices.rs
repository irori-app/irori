//! The author's installer choices of a collection, as this app's FOMOD
//! [`Choices`]. A collection stores, per step and group, the options chosen
//! by name and place; they fit only while the installer still looks the way
//! it did for the author.

use super::manifest::Choices as Saved;
use crate::fomod::{Choices, FileCheck, ModuleConfig};

/// The picks for `config` that `saved` stands for, or `None` when the
/// installer no longer matches (a step, group or option the author chose is
/// gone, renamed or moved) or the picks break a group's rule.
pub fn to_fomod(config: &ModuleConfig, saved: &Saved, files: FileCheck) -> Option<Choices> {
    let steps = saved.options.as_deref().unwrap_or_default();
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    let mut choices = Choices::default();
    for (s, step) in config.steps.iter().enumerate() {
        let defaults = config.default_step(s, &choices, files);
        let Some(chosen) = steps.iter().find(|c| same(&c.name, &step.name)) else {
            choices.0.push(defaults);
            continue;
        };
        let mut picks = Vec::new();
        for (g, group) in step.groups.iter().enumerate() {
            let Some(saved_group) = chosen.groups.iter().find(|c| same(&c.name, &group.name))
            else {
                picks.push(defaults.get(g).cloned().unwrap_or_default());
                continue;
            };
            let mut group_picks = vec![false; group.plugins.len()];
            for c in &saved_group.choices {
                let plugin = group.plugins.get(c.idx)?;
                if !same(&plugin.name, &c.name) {
                    return None;
                }
                if let Some(slot) = group_picks.get_mut(c.idx) {
                    *slot = true;
                }
            }
            picks.push(group_picks);
        }
        choices.0.push(picks);
    }
    // Only steps the answers lead to count.
    for s in 0..config.steps.len() {
        if !config.step_visible(s, &choices, files) {
            continue;
        }
        let groups = config.steps.get(s).map_or(0, |st| st.groups.len());
        if !(0..groups).all(|g| config.group_valid(s, g, &choices)) {
            return None;
        }
    }
    Some(choices)
}
