//! Presentation of the backend snapshot. Observation grants no window,
//! capture, save, mod, playtime or process-management capability.

use gpui_kit::{App, SharedString};
use irori_core::GameId;
use irori_core::activity::{Entry, Phase};

pub fn composed(surface: irori_core::activity_metrics::Surface, cx: &App) {
    irori_core::activity_metrics::composed(surface, || {
        crate::backend(cx).activity.snapshot().revision
    });
}

pub fn visible(cx: &App) -> Vec<Entry> {
    entries(None, cx)
}

/// Attribute a bar's contents to the exact revision used to draw it.
pub fn visible_on(surface: irori_core::activity_metrics::Surface, cx: &App) -> Vec<Entry> {
    entries(Some(surface), cx)
}

fn entries(surface: Option<irori_core::activity_metrics::Surface>, cx: &App) -> Vec<Entry> {
    let b = crate::backend(cx);
    let snapshot = b.activity.snapshot();
    if let Some(surface) = surface {
        irori_core::activity_metrics::composed(surface, || snapshot.revision);
    }
    snapshot
        .entries()
        .iter()
        .filter(|e| !b.concealed(&e.game))
        .cloned()
        .collect()
}

pub fn controlled(cx: &App) -> Vec<GameId> {
    let b = crate::backend(cx);
    b.activity
        .snapshot()
        .controlled()
        .filter(|id| !b.concealed(id))
        .cloned()
        .collect()
}

/// Only use an implicit shortcut when the target is unambiguous.
pub fn target(cx: &App) -> Option<GameId> {
    let b = crate::backend(cx);
    b.activity
        .snapshot()
        .unique_target()
        .filter(|id| !b.concealed(id))
}

pub fn current(entry: &Entry, cx: &App) -> bool {
    let b = crate::backend(cx);
    !b.concealed(&entry.game) && b.activity.snapshot().get(&entry.game) == Some(entry)
}

pub fn passive_key(id: &GameId, cx: &App) -> Option<&'static str> {
    let b = crate::backend(cx);
    let snap = b.activity.snapshot();
    let entry = snap.get(id)?;
    (!entry.controls() && entry.phase != Phase::Starting && !b.concealed(id))
        .then(|| phase_key(entry))
}

pub fn phase(entry: &Entry) -> SharedString {
    crate::i18n::t(phase_key(entry))
}

fn phase_key(entry: &Entry) -> &'static str {
    match entry.phase {
        Phase::Starting => "ui.status.launching",
        Phase::Playing if entry.origin.observed() => "ui.activity.external",
        Phase::Playing => "ui.status.playing",
        Phase::Handoff => "ui.activity.handoff",
        Phase::Finishing => "ui.activity.finishing",
    }
}

pub fn title(entry: &Entry, name: &str) -> SharedString {
    if entry.controls() {
        name.to_owned().into()
    } else {
        format!("{} · {}", phase(entry), name).into()
    }
}

/// Live statuses (installing, playing…) of games.
#[derive(Default)]
pub struct StatusModel {
    pub(super) statuses: std::collections::HashMap<GameId, irori_core::GameStatus>,
}

impl StatusModel {
    pub fn get(&self, id: &GameId) -> Option<&irori_core::GameStatus> {
        self.statuses.get(id)
    }

    pub fn kind(&self, id: &GameId) -> Option<irori_core::StatusKind> {
        self.statuses.get(id).map(|s| s.kind)
    }

    pub fn is_playing(&self, id: &GameId) -> bool {
        matches!(self.kind(id), Some(irori_core::StatusKind::Playing))
    }

    pub fn all(&self) -> impl Iterator<Item = &irori_core::GameStatus> {
        self.statuses.values()
    }

    pub fn playing(&self) -> impl Iterator<Item = &GameId> {
        self.statuses
            .values()
            .filter(|s| s.kind == irori_core::StatusKind::Playing)
            .map(|s| &s.id)
    }
}
