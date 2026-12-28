//! Fixed-size layout requests. The host owns the controls, content and focus.
//! A malformed optional region affects neither the palette nor the default UI.
use crate::{DesktopPackConfig, DiagnosticSeverity, PackDiagnostic};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Header {
    Cinema,
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Block {
    Information,
    Media,
    Achievements,
    Extensions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub block: Block,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub version: u8,
    pub header: Header,
    pub banner: bool,
    pub align: Align,
    pub inspector_percent: u8,
    pub stack_below_rem: u8,
    pub regions: [Region; 4],
}

pub const ULTRAWIDE_REM: f32 = 112.;
pub const SUPERWIDE_REM: f32 = 155.;

/// Horizontal page padding (in rem) scaled smoothly across window widths.
pub fn page_pad_x_rem(page_rem: f32) -> f32 {
    if page_rem < 45. {
        1.0
    } else if page_rem < ULTRAWIDE_REM {
        2.0
    } else if page_rem < SUPERWIDE_REM {
        2.5
    } else {
        3.0
    }
}

/// Width of the inspector side column (in rem) when the body uses two columns.
pub fn side_column_rem(page_rem: f32) -> f32 {
    if page_rem >= SUPERWIDE_REM {
        28.5
    } else if page_rem >= ULTRAWIDE_REM {
        25.5
    } else if page_rem >= 66. {
        22.5
    } else {
        20.5
    }
}

impl Page {
    pub fn read(d: &DesktopPackConfig) -> Result<Option<Self>> {
        let Some(raw) = d.extra.get("game_page") else {
            return Ok(None);
        };
        let request = Self::deserialize(raw)?;
        request.validate()?;
        Ok(Some(request))
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(self.version == 1, "game_page.version must be 1");
        ensure!(
            (25..=40).contains(&self.inspector_percent),
            "inspector_percent must be 25 to 40"
        );
        ensure!(
            (62..=95).contains(&self.stack_below_rem),
            "stack_below_rem must be 62 to 95"
        );
        for (i, r) in self.regions.iter().enumerate() {
            ensure!(
                !r.hidden || r.block != Block::Information,
                "information must stay visible"
            );
            ensure!(
                self.regions.iter().take(i).all(|p| p.block != r.block),
                "duplicate region"
            );
        }
        Ok(())
    }
    pub fn visible(self, block: Block) -> bool {
        self.regions.iter().any(|r| r.block == block && !r.hidden)
    }
    /// Reserve room for native actions, long labels and the compact inspector.
    pub fn tracks(self, width: f32) -> (bool, f32) {
        let side = (width * f32::from(self.inspector_percent) / 100.).clamp(18., 32.);
        (
            width >= f32::from(self.stack_below_rem) && width - side >= 38.,
            side,
        )
    }

    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        reorder(&mut self.regions, from, to)
    }
}

fn reorder<T>(list: &mut [T], from: usize, to: usize) -> bool {
    if from == to {
        return false;
    }
    let Some(range) = list.get_mut(from.min(to)..=from.max(to)) else {
        return false;
    };
    if from < to {
        range.rotate_left(1);
    } else {
        range.rotate_right(1);
    }
    true
}

pub(crate) fn diagnose(d: &DesktopPackConfig, out: &mut Vec<PackDiagnostic>) {
    if let Err(err) = Page::read(d) {
        out.push(PackDiagnostic {
            severity: DiagnosticSeverity::Warning,
            code: "desktop.game_page".into(),
            field_path: "desktop.game_page".into(),
            message: format!("Using the native game page. {err}"),
            contrast: None,
            fix: None,
        });
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shelf {
    ContinuePlaying,
    Installed,
    Collections,
    Extensions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub shelf: Shelf,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Home {
    pub version: u8,
    pub hero: crate::home::Step,
    pub density: crate::home::Step,
    pub rows: [Row; 4],
}

impl Home {
    pub fn read(bp: &crate::BigPicturePackConfig) -> Result<Option<Self>> {
        let Some(raw) = bp.extra.get("home") else {
            return Ok(None);
        };
        let value = Self::deserialize(raw)?;
        value.validate()?;
        Ok(Some(value))
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(self.version == 1, "home.version must be 1");
        for (i, r) in self.rows.iter().enumerate() {
            ensure!(
                !r.hidden || r.shelf != Shelf::Installed,
                "keep the installed shelf visible"
            );
            ensure!(
                !self.rows.iter().take(i).any(|p| p.shelf == r.shelf),
                "duplicate Home shelf"
            );
        }
        Ok(())
    }
    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        reorder(&mut self.rows, from, to)
    }
}

/// The visual presets and the two downloadable examples share the same data.
pub fn example_regions(compact: bool) -> Result<(Page, Home)> {
    use anyhow::Context as _;
    let bytes: &[u8] = if compact {
        include_bytes!("../examples/compact/manifest.json")
    } else {
        include_bytes!("../examples/cinema/manifest.json")
    };
    let m: crate::PackManifest = serde_json::from_slice(bytes)?;
    let page =
        Page::read(m.desktop.as_ref().context("missing desktop")?)?.context("missing page")?;
    let home = Home::read(m.bigpicture.as_ref().context("missing bigpicture")?)?
        .context("missing home")?;
    Ok((page, home))
}
#[cfg(test)]
#[path = "regions_tests.rs"]
mod tests;
