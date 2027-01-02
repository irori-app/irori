//! Older packs keep their palettes next to the manifest. Read a selected
//! surface on its worker. Never serialize these fields into the original.
use std::{path::Path, sync::OnceLock};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{
    MAX_MANIFEST_BYTES, PackManifest, PackTarget, ThemeModePref, ThemeSeed, parse_hex_rgba,
    validate::read_pack_file,
};

pub(crate) struct Palette {
    pub seed: ThemeSeed,
    pub prefix: &'static str,
    pub foreground_key: &'static str,
}

pub(crate) fn read(dir: &Path, path: &str) -> Result<Option<Palette>> {
    let data = read_pack_file(dir, path, MAX_MANIFEST_BYTES)?;
    let root: Value = serde_json::from_slice(&data).context("parse palette JSON")?;
    let (colors, prefix) = match root.get("colors") {
        Some(c) => (c, "colors."),
        None => (&root, ""),
    };
    ensure!(colors.is_object(), "expected a color object");
    let color = |key: &str| -> Result<Option<String>> {
        let Some(value) = colors.get(key).filter(|v| !v.is_null()) else {
            return Ok(None);
        };
        let text = value
            .as_str()
            .with_context(|| format!("{prefix}{key} must be a hex color"))?;
        parse_hex_rgba(text).with_context(|| format!("invalid {prefix}{key}"))?;
        Ok(Some(text.into()))
    };
    let surface = color("surface")?;
    let background = color("background")?.or_else(|| surface.clone());
    let foreground_key = if colors.get("foreground").is_some() {
        "foreground"
    } else {
        "text"
    };
    let foreground = color(foreground_key)?;
    let accent = color("accent")?;
    let highlight = color("highlight")?;
    let (Some(background), Some(foreground)) = (background, foreground) else {
        return Ok(None);
    };
    let mut seed = ThemeSeed {
        mode: ThemeModePref::Auto,
        surface: surface.unwrap_or_else(|| background.clone()),
        background,
        accent: accent.unwrap_or_else(|| foreground.clone()),
        foreground,
        highlight,
    };
    // A v1 file represents a fixed scheme. Keep the same colors when the OS changes.
    seed.mode = if seed.resolved_is_dark()? {
        ThemeModePref::Dark
    } else {
        ThemeModePref::Light
    };
    Ok(Some(Palette {
        seed,
        prefix,
        foreground_key,
    }))
}

pub(super) fn path(m: &PackManifest, target: PackTarget) -> Option<&str> {
    if m.seed.is_some() {
        return None;
    }
    match target {
        PackTarget::Desktop => m.desktop.as_ref()?.palette.as_deref(),
        PackTarget::Bigpicture => {
            let bp = m.bigpicture.as_ref()?;
            if bp.seed.is_some() {
                return None;
            }
            bp.theme.as_deref()
        }
    }
}

pub(super) fn load(dir: &Path, path: &str) -> Option<ThemeSeed> {
    match read(dir, path) {
        Ok(value) => value.map(|v| v.seed),
        Err(error) => {
            tracing::warn!(%error,"skipping unreadable external palette");
            None
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Cache {
    desktop: OnceLock<Option<Box<ThemeSeed>>>,
    screen: OnceLock<Option<Box<ThemeSeed>>>,
}

impl Cache {
    pub(crate) fn get(
        &self,
        entry: &crate::InstalledPack,
        target: PackTarget,
    ) -> Option<&ThemeSeed> {
        let rel = path(&entry.manifest, target)?;
        let cache = match target {
            PackTarget::Desktop => &self.desktop,
            PackTarget::Bigpicture => &self.screen,
        };
        cache
            .get_or_init(|| load(&entry.dir, rel).map(Box::new))
            .as_deref()
    }
}
