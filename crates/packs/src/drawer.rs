//! Optional, independently versioned requests for the native Quick Access drawer.
use super::{DesktopPackConfig, DiagnosticSeverity, PackDiagnostic};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overlay {
    pub version: u8,
    #[serde(with = "opaque")]
    pub accent: [u8; 3],
    pub radius_rem: f32,
    pub typography_scale: f32,
}

mod opaque {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 3], D::Error> {
        let hex = String::deserialize(d)?;
        if hex.len() != 7 || !hex.starts_with('#') || !hex.is_ascii() {
            return Err(D::Error::custom("expected #RRGGBB"));
        }
        let (r, g, b, _) = crate::parse_hex_rgba(&hex).map_err(D::Error::custom)?;
        Ok([r, g, b])
    }
    pub fn serialize<S: Serializer>([r, g, b]: &[u8; 3], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}"))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    #[default]
    None,
    Fade,
    Tint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transitions {
    pub version: u8,
    #[serde(default)]
    pub open: Effect,
    #[serde(default)]
    pub close: Effect,
    #[serde(default)]
    pub focus: Effect,
    #[serde(default)]
    pub content: Effect,
}

impl Overlay {
    pub fn validate(self) -> Result<()> {
        ensure!(self.version == 1, "overlay.version must be 1");
        ensure!(
            (0.0..=0.9).contains(&self.radius_rem),
            "overlay.radius_rem must be 0 to 0.9"
        );
        ensure!(
            (1.0..=1.2).contains(&self.typography_scale),
            "overlay.typography_scale must be 1 to 1.2"
        );
        Ok(())
    }
    pub(crate) fn read(d: &DesktopPackConfig) -> Result<Option<Self>> {
        let Some(raw) = d.extra.get("overlay") else {
            return Ok(None);
        };
        let value = Self::deserialize(raw)?;
        value.validate()?;
        Ok(Some(value))
    }
}

impl Transitions {
    pub fn validate(self) -> Result<()> {
        ensure!(self.version == 1, "transitions.version must be 1");
        Ok(())
    }
    pub(crate) fn read(d: &DesktopPackConfig) -> Result<Option<Self>> {
        let Some(raw) = d.extra.get("transitions") else {
            return Ok(None);
        };
        let value = Self::deserialize(raw)?;
        value.validate()?;
        Ok(Some(value))
    }
}

pub(crate) fn diagnose(d: &DesktopPackConfig, out: &mut Vec<PackDiagnostic>) {
    for (field, problem) in [
        ("desktop.overlay", Overlay::read(d).err()),
        ("desktop.transitions", Transitions::read(d).err()),
    ] {
        if let Some(err) = problem {
            out.push(PackDiagnostic {
                severity: DiagnosticSeverity::Warning,
                code: field.into(),
                field_path: field.into(),
                message: format!("Using the native drawer default for {field}. {err}"),
                contrast: None,
                fix: None,
            });
        }
    }
}
