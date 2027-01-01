//! The editor and the generator share these small, bounded choices.
use super::{GAMES, Layout, Recipe};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Time {
    #[default]
    Any,
    Short,
    Long,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Chart {
    #[default]
    Off,
    Hours,
    Installed,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Block {
    Summary,
    Covers,
    Hero,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Design {
    pub time: Time,
    pub any: bool,
    pub most_played: bool,
    pub chart: Chart,
    pub blocks: Vec<Block>,
    pub shelf: bool,
}

impl Default for Design {
    fn default() -> Self {
        Self {
            time: Time::Any,
            any: false,
            most_played: false,
            chart: Chart::Off,
            blocks: vec![Block::Summary, Block::Covers],
            shelf: false,
        }
    }
}

impl Design {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            (1..=3).contains(&self.blocks.len()),
            "Choose one to three blocks"
        );
        for block in &self.blocks {
            ensure!(
                self.blocks.iter().filter(|b| *b == block).count() == 1,
                "Duplicate panel block"
            );
        }
        Ok(())
    }
    pub fn toggle_block(&mut self, b: Block) {
        if !self.blocks.contains(&b) {
            if self.blocks.len() < 3 {
                self.blocks.push(b);
            }
        } else if self.blocks.len() > 1 {
            self.blocks.retain(|v| *v != b);
        }
    }
    pub fn move_block(&mut self, from: usize, to: usize) {
        if from != to && from < self.blocks.len() && to < self.blocks.len() {
            let block = self.blocks.remove(from);
            self.blocks.insert(to, block);
        }
    }
}

impl Recipe {
    pub fn studio() -> Self {
        Self {
            design: Some(Design::default()),
            ..Self::default()
        }
    }
    pub fn design_mut(&mut self) -> &mut Design {
        self.design.get_or_insert_with(Design::default)
    }
    pub fn preset(&mut self, stats: bool) {
        let title = std::mem::take(&mut self.title);
        *self = Self {
            title,
            ..Self::studio()
        };
        if stats {
            self.installed = false;
            self.unplayed = false;
            self.alphabetical = false;
            let d = self.design_mut();
            d.most_played = true;
            d.chart = Chart::Hours;
        }
    }
    pub fn select(&mut self, layout: Layout) {
        if self.layout == layout {
            return;
        }
        self.layout = layout;
        self.source = super::Source::for_layout(layout);
        if matches!(layout, Layout::Panel | Layout::Collection) {
            self.design_mut();
        } else {
            self.design = None;
            self.public = false;
        }
    }
    fn matches(&self, installed: bool, min: u32) -> bool {
        let mut conditions = [None; 3];
        conditions[0] = self.installed.then_some(installed);
        conditions[1] = self.unplayed.then_some(min == 0);
        conditions[2] = match self.design.as_ref().map(|d| d.time).unwrap_or_default() {
            Time::Any => None,
            Time::Short => Some((1..60).contains(&min)),
            Time::Long => Some(min >= 60),
        };
        if self.design.as_ref().is_some_and(|d| d.any) && conditions.iter().any(Option::is_some) {
            conditions.into_iter().flatten().any(|matched| matched)
        } else {
            conditions.into_iter().flatten().all(|matched| matched)
        }
    }
    /// Fixed sample ordering avoids sorting or reading a library during render.
    pub fn preview(&self) -> Vec<&'static str> {
        let order = if self.design.as_ref().is_some_and(|d| d.most_played) {
            [4, 1, 0, 2, 3]
        } else if self.alphabetical {
            [3, 2, 4, 0, 1]
        } else {
            [0, 1, 2, 3, 4]
        };
        order
            .into_iter()
            .filter_map(|index| GAMES.get(index))
            .filter(|(_, i, m)| self.matches(*i, *m))
            .map(|(title, _, _)| *title)
            .collect()
    }
    pub fn preview_series(&self) -> Vec<u16> {
        let chart = self.design.as_ref().map(|d| d.chart).unwrap_or_default();
        let mut out = match chart {
            Chart::Off => return vec![],
            Chart::Hours => vec![0; 4],
            Chart::Installed => vec![0; 2],
        };
        for (_, installed, minutes) in GAMES {
            if self.matches(installed, minutes) {
                let bucket = if chart == Chart::Installed {
                    usize::from(!installed)
                } else {
                    match minutes {
                        0 => 0,
                        1..=59 => 1,
                        60..=299 => 2,
                        _ => 3,
                    }
                };
                if let Some(n) = out.get_mut(bucket) {
                    *n += 1;
                }
            }
        }
        out
    }
}
