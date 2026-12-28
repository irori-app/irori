//! Editor data stays separate from installed packages and user overrides.
//! A draft may have unfinished contrast, but is never accepted as an add-on.
mod file;
mod options;

use super::{Attachment, Desktop, Draft, Media, Review, Scope, Screen, history};
use crate::{PackManifest, PackTarget, ValidationProfile, layout::DesktopLayout};
use anyhow::{Context, Result, ensure};
use irori_addon_options::Target;
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

/// All source media is immutable. History shares it by reference and discards
/// the oldest steps if replaced images would exceed the editor memory budget.
#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    pub draft: Draft,
    pub files: Vec<Attachment>,
    pub controls: BTreeMap<Target, String>,
    pub allow_remix: bool,
}

impl Design {
    pub fn new(draft: Draft) -> Self {
        Self {
            draft,
            files: Vec::new(),
            controls: BTreeMap::new(),
            allow_remix: false,
        }
    }

    pub fn template() -> Result<Self> {
        let m = PackManifest::parse_bytes_with_profile(
            include_bytes!("../../examples/aurora/manifest.json"),
            ValidationProfile::HubStrict,
            None,
            None,
        )?;
        let mut design = Self::visuals(&m)?;
        design.draft.name = "Aurora".into();
        Ok(design)
    }

    /// The author opts into copying the visual settings. Files, option labels,
    /// credits, private IDs, author identity and redistribution flags never carry over.
    pub fn copy(m: &PackManifest) -> Result<Self> {
        ensure!(
            m.extra.get("allow_remix").and_then(|v| v.as_bool()) == Some(true),
            "the author has not enabled visual copies"
        );
        Self::visuals(m)
    }

    fn visuals(source: &PackManifest) -> Result<Self> {
        let mut m = source.clone();
        crate::options::apply(&mut m, &Default::default());
        let desktop = m.supports_surface(PackTarget::Desktop);
        let screen = m.supports_surface(PackTarget::Bigpicture);
        let scope = match (desktop, screen) {
            (true, true) => Scope::Both,
            (true, false) => Scope::Desktop,
            (false, true) => Scope::BigScreen,
            _ => anyhow::bail!("no visual targets"),
        };
        let seed = m
            .seed
            .as_ref()
            .or_else(|| m.bigpicture_seed())
            .context("no portable palette")?;
        let mut d = Desktop::new(seed.clone());
        let mut s = Screen::new(m.bigpicture_seed().unwrap_or(seed).clone());
        if desktop && let Some(config) = &m.desktop {
            let layout = DesktopLayout::from_config(config);
            d.game_page = layout.game_page;
            d.overlay = layout.overlay;
            d.transitions = layout.transitions;
            d.typography = layout.typography.unwrap_or(d.typography);
            d.border = layout.surfaces.border.unwrap_or(d.border);
            d.opacity = layout.surfaces.opacity.unwrap_or(d.opacity);
            d.sidebar = match layout.sidebar_rem {
                Some(w) if w < 13. => "compact",
                Some(w) if w > 15. => "wide",
                _ => "standard",
            }
            .into();
            d.density = layout.density.unwrap_or_default();
            d.radius = layout.radius.unwrap_or(d.radius);
            d.lift = layout.lift.unwrap_or(d.lift);
            if let Some(f) = &config.font
                && super::check_font(f).is_ok()
            {
                d.font = f.clone();
            }
        }
        if screen && let Some(config) = &m.bigpicture {
            if let Some(f) = &config.font
                && super::check_font(f).is_ok()
            {
                s.font = f.clone();
            }
            if let Some(layout) = &config.layout_preset {
                s.layout = layout.clone();
            }
            s.home = crate::regions::Home::read(config).ok().flatten();
            s.covers = config.covers.clone().unwrap_or_default();
            s.focus = config.focus.clone().unwrap_or_default();
            s.auto_accent = config.auto_accent.unwrap_or_default();
        }
        let design = Self::new(Draft {
            name: String::new(),
            scope,
            desktop: d,
            screen: s,
        });
        design.check()?;
        Ok(design)
    }

    pub fn includes(&self, kind: Media) -> bool {
        match kind {
            Media::PlayIcon => self.draft.scope.desktop(),
            Media::AcceptGlyph | Media::MoveCue => self.draft.scope.screen(),
            _ => true,
        }
    }

    pub fn review(&self) -> Result<Review> {
        let included: Vec<_> = self
            .files
            .iter()
            .filter(|a| self.includes(a.kind()))
            .cloned()
            .collect();
        let mut review = self.draft.review(&included)?;
        self.apply_controls(&mut review.manifest)?;
        if self.allow_remix {
            review
                .manifest
                .extra
                .insert("allow_remix".into(), json!(true));
        }
        review
            .manifest
            .validate_for_profile(ValidationProfile::HubStrict)?;
        Ok(review)
    }
}

pub struct Session {
    original: Design,
    current: Design,
    past: Vec<Design>,
    future: Vec<Design>,
}

impl Session {
    pub fn new(design: Design) -> Self {
        Self {
            original: design.clone(),
            current: design,
            past: Vec::new(),
            future: Vec::new(),
        }
    }
    pub fn current(&self) -> &Design {
        &self.current
    }
    pub fn original(&self) -> &Design {
        &self.original
    }
    pub fn can_step(&self, forward: bool) -> bool {
        if forward {
            !self.future.is_empty()
        } else {
            !self.past.is_empty()
        }
    }
    pub fn step(&mut self, forward: bool) -> bool {
        if !self.can_step(forward) {
            return false;
        }
        let Some(next) = history::step(
            &mut self.past,
            &mut self.future,
            forward,
            self.current.clone(),
        ) else {
            return false;
        };
        self.current = next;
        true
    }
    pub fn change(&mut self, edit: impl FnOnce(&mut Design)) -> bool {
        let before = self.current.clone();
        edit(&mut self.current);
        if before == self.current {
            return false;
        }
        history::record(&mut self.past, &mut self.future, before);
        self.trim_media();
        true
    }
    pub fn reset(&mut self) -> bool {
        let original = self.original.clone();
        self.change(|d| *d = original)
    }
    fn trim_media(&mut self) {
        let mut seen = HashSet::new();
        let mut used = 0;
        let mut count = |d: &Design| {
            for file in &d.files {
                if seen.insert(file.data.as_ptr()) {
                    used += file.size();
                }
            }
            used
        };
        count(&self.original);
        count(&self.current);
        let keep = self
            .past
            .iter()
            .rev()
            .take_while(|d| count(d) <= 24 * 1024 * 1024)
            .count();
        self.past.drain(..self.past.len() - keep);
    }
}

#[cfg(test)]
mod tests;
