//! Visual-only snapshots. Build a new manifest with a closed set of values.
//! No source pack, installed directory or user profile crosses the export boundary.
mod assets;
pub mod history;
mod picture;
pub mod profile;
pub mod studio;
mod transfer;
pub use assets::{Attachment, Media};
pub use transfer::{Export, legacy_visual, load_card, load_widget, save_card, save_widget};

use crate::{
    BpAutoAccent, BpCoverStyle, BpFocusStyle, PackManifest, PackTarget, ThemeSeed,
    ValidationProfile, contrast::*, home::PRESETS, slugify_pack_name,
};
use anyhow::{Context as _, Result, ensure};
use irori_settings_schema::settings::Density;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Desktop,
    BigScreen,
    #[default]
    Both,
}

impl Scope {
    pub fn desktop(self) -> bool {
        self != Self::BigScreen
    }
    pub fn screen(self) -> bool {
        self != Self::Desktop
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Desktop {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_page: Option<crate::regions::Page>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<crate::drawer::Overlay>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitions: Option<crate::drawer::Transitions>,
    pub seed: ThemeSeed,
    pub font: String,
    pub typography: f32,
    pub border: f32,
    pub opacity: f32,
    pub sidebar: String,
    pub density: Density,
    pub radius: f32,
    pub lift: f32,
}

impl Desktop {
    pub fn new(seed: ThemeSeed) -> Self {
        Self {
            seed,
            game_page: None,
            overlay: None,
            transitions: None,
            font: "irori".into(),
            typography: 1.,
            border: 1.,
            opacity: 0.9,
            sidebar: "standard".into(),
            density: Density::default(),
            radius: 8.,
            lift: 3.,
        }
    }

    fn check(&self) -> Result<()> {
        if let Some(t) = self.transitions {
            t.validate()?;
        }
        if let Some(o) = self.overlay {
            o.validate()?;
        }
        if let Some(p) = self.game_page {
            p.validate()?;
        }
        check_font(&self.font)?;
        ensure!(
            matches!(self.sidebar.as_str(), "compact" | "standard" | "wide"),
            "desktop.sidebar.style"
        );
        for (value, min, max, field) in [
            (self.typography, 0.8, 1.4, "geometry.typography_scale"),
            (self.border, 0.5, 4., "geometry.border_width"),
            (self.opacity, 0.3, 1., "glass.opacity"),
            (self.radius, 0., 24., "card.radius"),
            (self.lift, 0., 12., "card.hover_lift"),
        ] {
            ensure!((min..=max).contains(&value), "desktop.{field}");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<crate::regions::Home>,
    pub seed: ThemeSeed,
    pub font: String,
    pub layout: String,
    pub covers: BpCoverStyle,
    pub focus: BpFocusStyle,
    pub auto_accent: BpAutoAccent,
}

impl Screen {
    pub fn new(seed: ThemeSeed) -> Self {
        Self {
            seed,
            font: "irori".into(),
            home: None,
            layout: "cinema".into(),
            covers: Default::default(),
            focus: Default::default(),
            auto_accent: Default::default(),
        }
    }

    fn check(&self) -> Result<()> {
        if let Some(p) = self.home {
            p.validate()?;
        }
        check_font(&self.font)?;
        ensure!(
            PRESETS.contains(&self.layout.as_str()),
            "bigpicture.layout_preset"
        );
        ensure!(
            matches!(
                self.covers.shape.as_deref(),
                None | Some("auto" | "portrait" | "square" | "landscape")
            ),
            "bigpicture.covers.shape"
        );
        ensure!(
            matches!(
                self.covers.size.as_deref(),
                None | Some("small" | "medium" | "large")
            ),
            "bigpicture.covers.size"
        );
        ensure!(
            matches!(
                self.covers.corners.as_deref(),
                None | Some("sharp" | "rounded" | "round")
            ),
            "bigpicture.covers.corners"
        );
        ensure!(
            matches!(
                self.focus.style.as_deref(),
                None | Some("ring" | "glow" | "both")
            ),
            "bigpicture.focus.style"
        );
        ensure!(
            self.focus.scale.is_none_or(|n| (1.0..=1.35).contains(&n)),
            "bigpicture.focus.scale"
        );
        ensure!(
            self.focus
                .border_width_px
                .is_none_or(|n| (1.0..=8.).contains(&n)),
            "bigpicture.focus.border_width_px"
        );
        Ok(())
    }
}

fn check_font(s: &str) -> Result<()> {
    ensure!(matches!(s, "irori" | "system" | "serif" | "mono"), "font");
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub name: String,
    pub scope: Scope,
    pub desktop: Desktop,
    pub screen: Screen,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub surface: PackTarget,
    pub field: &'static str,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug)]
pub struct Review {
    pub(crate) manifest: PackManifest,
    pub(crate) media: Vec<Attachment>,
    pub corrections: Vec<Change>,
    /// Minimum text and accent contrast across both backgrounds of each selected surface.
    pub text_ratio: f64,
    pub accent_ratio: f64,
}

pub(super) fn label(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= max
        && s.chars()
            .all(|c| c.is_alphanumeric() || " ._+&()'-".contains(c))
        && !s.contains("..")
}

impl Draft {
    /// Pure, deterministic review. Never touches a path, loads a font or decodes a picture.
    pub fn review(&self, attachments: &[Attachment]) -> Result<Review> {
        let name = self.name.trim();
        crate::public_text::field("name", name)?;
        ensure!(label(name, 60), "name");
        let mut targets = Vec::new();
        let mut corrections = Vec::new();
        let mut ratios = (21.0, 21.0);
        let d = &self.desktop;
        let b = &self.screen;
        let mut root = None;
        let mut desktop = None;
        let mut bigpicture = None;
        if self.scope.desktop() {
            d.check()?;
            targets.push(PackTarget::Desktop);
            root = Some(checked(
                &d.seed,
                PackTarget::Desktop,
                &mut corrections,
                &mut ratios,
            )?);
            desktop = Some(json!({
                "font":d.font, "geometry":{"typography_scale":d.typography,"border_width":d.border},
                "glass":{"opacity":d.opacity},"sidebar":{"style":d.sidebar},
                "card":{"density":d.density,"radius":d.radius,"hover_lift":d.lift}
            }));
        }
        if self.scope.screen() {
            b.check()?;
            targets.push(PackTarget::Bigpicture);
            let seed = checked(
                &b.seed,
                PackTarget::Bigpicture,
                &mut corrections,
                &mut ratios,
            )?;
            let same = root.get_or_insert_with(|| seed.clone()) == &seed;
            bigpicture = Some(json!({
                "seed":(!same).then_some(seed),"font":b.font,"layout_preset":b.layout,
                "covers":b.covers,"focus":b.focus,"auto_accent":b.auto_accent
            }));
        }
        let slug = slugify_pack_name(name);
        let id = if slug == "pack" {
            let suffix: String = crate::crypto::sha256_hex(name.as_bytes())
                .chars()
                .take(10)
                .collect();
            format!("community.pack-{suffix}")
        } else {
            format!("community.{slug}")
        };
        let mut manifest: PackManifest = serde_json::from_value(json!({
            "manifest_version":2,"name":name,"id":id,"version":studio::PackVersion::default().to_string(),
            "targets":targets,"seed":root,"desktop":desktop,"bigpicture":bigpicture,
            "assets":{"preview":"preview.png"}
        }))?;
        if let Some(config) = &mut manifest.desktop {
            if let Some(o) = d.overlay {
                config
                    .extra
                    .insert("overlay".into(), serde_json::to_value(o)?);
            }
            if let Some(t) = d.transitions {
                config
                    .extra
                    .insert("transitions".into(), serde_json::to_value(t)?);
            }
        }
        if let (Some(config), Some(page)) = (&mut manifest.desktop, d.game_page) {
            config
                .extra
                .insert("game_page".into(), serde_json::to_value(page)?);
        }
        if let (Some(config), Some(home)) = (&mut manifest.bigpicture, b.home) {
            config
                .extra
                .insert("home".into(), serde_json::to_value(home)?);
        }
        assets::declare(&mut manifest, attachments)?;
        manifest.validate_for_profile(ValidationProfile::HubStrict)?;
        Ok(Review {
            manifest,
            media: attachments.to_vec(),
            corrections,
            text_ratio: ratios.0,
            accent_ratio: ratios.1,
        })
    }
}

impl Review {
    /// Attach an explicit public credit before sealing the ZIP. Never infer
    /// authorship or redistribution rights from a local account or a remix.
    pub fn with_attribution(mut self, author: &str, license: &str) -> Result<Self> {
        crate::submission::attribution(author, license)?;
        self.manifest.author = author.to_owned();
        self.manifest.license = license.to_owned();
        self.manifest
            .validate_for_profile(ValidationProfile::HubStrict)?;
        Ok(self)
    }

    pub fn manifest(&self) -> &PackManifest {
        &self.manifest
    }
    pub fn preview(&self) -> Result<Vec<u8>> {
        picture::draw(&self.manifest, None)
    }

    pub fn preview_with_font(&self, font_bytes: &[u8]) -> Result<Vec<u8>> {
        picture::draw(&self.manifest, Some(font_bytes))
    }
}

fn checked(
    seed: &ThemeSeed,
    surface: PackTarget,
    changes: &mut Vec<Change>,
    ratios: &mut (f64, f64),
) -> Result<ThemeSeed> {
    let rgb = |s: &str| {
        ensure!(
            s.len() == 7 && s.starts_with('#') && s.bytes().skip(1).all(|c| c.is_ascii_hexdigit()),
            "color"
        );
        parse_hex_rgb(s)
    };
    let bg = rgb(&seed.background)?;
    let panel = rgb(&seed.surface)?;
    let mut fix = |field, raw: &str, minimum: f64, best: &mut f64| -> Result<String> {
        let original = rgb(raw)?;
        let ratio = |fg| contrast_ratio(fg, bg).min(contrast_ratio(fg, panel));
        let mut color = original;
        if ratio(original) < minimum {
            let candidates = [
                adjust_foreground_for_contrast(original, bg, minimum + 0.05),
                adjust_foreground_for_contrast(original, panel, minimum + 0.05),
                (255, 255, 255),
                (0, 0, 0),
            ];
            color = candidates
                .into_iter()
                .find(|c| ratio(*c) >= minimum)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "contrast: background and surface need a common readable {field}"
                    )
                })?;
            changes.push(Change {
                surface,
                field,
                before: raw.to_owned(),
                after: format_hex_rgb(color),
            });
        }
        *best = best.min(ratio(color));
        Ok(format_hex_rgb(color))
    };
    Ok(ThemeSeed {
        mode: seed.mode,
        background: format_hex_rgb(bg),
        surface: format_hex_rgb(panel),
        foreground: fix("foreground", &seed.foreground, 4.5, &mut ratios.0)?,
        accent: fix("accent", &seed.accent, 3.0, &mut ratios.1)?,
        highlight: seed
            .highlight
            .as_ref()
            .map(|s| fix("highlight", s, 3.0, &mut ratios.1))
            .transpose()?,
    })
}

#[cfg(test)]
mod tests;

/// Resolve both the contact sheet and Studio samples with the same neutral
/// context (no system or game-specific override) as a portable preview.
pub struct Sample {
    pub bg: String,
    pub panel: String,
    pub text: String,
    pub accent: String,
    pub scale: f32,
    pub radius: f32,
}

impl Sample {
    fn resolve(m: &PackManifest, tv: bool) -> Result<Self> {
        if tv {
            let config = m.bigpicture.as_ref();
            let c = crate::derive::derive_bigpicture_tokens(
                m.bigpicture_seed().context("Big Screen")?,
                config,
                &Default::default(),
                None,
                None,
            )?;
            let radius = match config
                .and_then(|b| b.covers.as_ref())
                .and_then(|c| c.corners.as_deref())
            {
                Some("sharp") => 0.,
                Some("round") => 24.,
                _ => 12.,
            };
            Ok(Self {
                bg: c.background,
                panel: c.surface,
                text: c.foreground,
                accent: c.accent,
                scale: 1.,
                radius,
            })
        } else {
            let c = crate::derive::vivaldi_derive(
                m.seed.as_ref().context("Desktop")?,
                &Default::default(),
                m.desktop.as_ref(),
                None,
                None,
            )?;
            let token = |key: &str| c.colors.get(key).cloned().with_context(|| key.to_owned());
            Ok(Self {
                bg: token("background")?,
                panel: token("panel.background")?,
                text: token("foreground")?,
                accent: token("primary.background")?,
                scale: c.typography_scale,
                radius: c.card_radius,
            })
        }
    }
}

impl Review {
    pub fn sample(&self, tv: bool) -> Result<Sample> {
        Sample::resolve(&self.manifest, tv)
    }
}
